use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail, ensure};
use futures_util::StreamExt;
use iroh::{
    Endpoint, EndpointId, RelayUrl, Watcher,
    endpoint::{Connection, RecvStream, SendStream},
};
use serde::{Deserialize, Serialize};
use tokio::{
    sync::{Mutex, broadcast, watch},
    time::{interval, sleep, timeout},
};
use tokio_util::{
    codec::{FramedRead, LinesCodec},
    sync::CancellationToken,
};

use crate::{
    access::Authority,
    config::{Enrollment, Mesh},
    health::Health,
    relay::{self, Bootstrap},
    roster::{HEARTBEAT, Hints, Member, Roster, Table, retry},
    templates,
};

pub const ALPN: &[u8] = b"herdrd/control/1";
pub type Routes = watch::Receiver<Option<Arc<Roster>>>;
type Publisher = watch::Sender<Option<Arc<Roster>>>;
type Input = FramedRead<RecvStream, LinesCodec>;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
enum Frame {
    Join {
        name: String,
        secret: String,
        hints: Hints,
    },
    Heartbeat(Hints),
    Leave,
    Roster(Arc<Roster>),
    Pong,
    Rejected,
    Revoked,
}

fn input(stream: RecvStream) -> Input {
    FramedRead::new(stream, LinesCodec::new_with_max_length(1024 * 1024))
}

async fn read(reader: &mut Input) -> Result<Frame> {
    let line = reader.next().await.context("control stream ended")??;
    serde_json::from_str(&line).map_err(|_| anyhow::anyhow!("invalid control frame"))
}

async fn send(writer: &mut SendStream, frame: Frame) -> Result<()> {
    let mut bytes = serde_json::to_vec(&frame)?;
    bytes.push(b'\n');
    timeout(HEARTBEAT, writer.write_all(&bytes)).await??;
    Ok(())
}

fn hints(endpoint: &Endpoint) -> Hints {
    let addr = endpoint.addr();
    Hints {
        addresses: addr.ip_addrs().copied().collect(),
        relay: addr.relay_urls().next().cloned(),
    }
}

pub struct Directory {
    mesh: Arc<Mesh>,
    pub authority: Arc<Authority>,
    table: Mutex<Table>,
    updates: broadcast::Sender<Arc<Roster>>,
    local: Publisher,
}

impl Directory {
    pub fn new(
        endpoint: &Endpoint,
        mesh: Arc<Mesh>,
        authority: Arc<Authority>,
        local: Publisher,
    ) -> Self {
        Self {
            mesh,
            authority,
            table: Mutex::new(Table::new(endpoint.id(), None, Instant::now())),
            updates: broadcast::channel(64).0,
            local,
        }
    }

    // Publish under the mutation lock so a subscriber cannot see a gap or reordering.
    fn publish(&self, table: &Table) {
        let view = Arc::new(table.snapshot(
            self.mesh.primary().clone(),
            self.authority.policy.clone(),
            self.authority.book().revoked(),
        ));
        self.local.send_replace(Some(view.clone()));
        let _ = self.updates.send(view);
    }

    pub async fn members(&self) -> Result<Vec<serde_json::Value>> {
        ensure!(self.authority.active(), "not the active server");
        let table = self.table.lock().await;
        let book = self.authority.book();
        let mut rows = Vec::new();
        if let Some(view) = self.local.borrow().as_ref() {
            for m in &view.members {
                if book.devices.get(&m.id).is_some_and(|d| d.revoked) {
                    continue;
                }
                rows.push(serde_json::json!({
                    "name": m.name, "id": m.id, "state": "online",
                    "last_heartbeat_secs": table.last_seen(m.id).map(|t| t.elapsed().as_secs_f64()),
                }));
            }
        }
        for (id, device) in &book.devices {
            if device.revoked || table.last_seen(*id).is_none() {
                rows.push(serde_json::json!({
                    "name": device.name, "id": id,
                    "state": if device.revoked { "revoked" } else { "offline" }
                }));
            }
        }
        Ok(rows)
    }

    pub async fn maintain(
        self: Arc<Self>,
        endpoint: Endpoint,
        stop: CancellationToken,
    ) -> Result<()> {
        loop {
            let authority = self.authority.clone();
            if tokio::task::spawn_blocking(move || authority.elect()).await?? {
                break;
            }
            tokio::select! {
                _ = stop.cancelled() => return Ok(()),
                _ = sleep(Duration::from_secs(1)) => (),
            }
        }
        let hub = self.authority.hub.clone().map(|name| Member {
            id: endpoint.id(),
            name,
            hints: hints(&endpoint),
        });
        let mut books = self.authority.subscribe();
        {
            let mut table = self.table.lock().await;
            *table = Table::new(endpoint.id(), hub, Instant::now());
            self.publish(&table);
            self.authority.activate();
        }
        log::info!("discovery active at {}", self.mesh.primary());
        let mut clock = interval(Duration::from_secs(1));
        let mut addr = endpoint.watch_addr();
        loop {
            tokio::select! {
                _ = stop.cancelled() => return Ok(()),
                _ = clock.tick() => (),
                _ = addr.updated() => (),
                _ = books.changed() => (),
            }
            let mut table = self.table.lock().await;
            let revoked = self.authority.book().revoked();
            if table.maintain(Instant::now(), hints(&endpoint), &revoked)
                || self
                    .local
                    .borrow()
                    .as_ref()
                    .is_some_and(|v| v.revoked != revoked)
            {
                self.publish(&table);
            }
        }
    }

    pub async fn accept(&self, conn: Connection) -> Result<()> {
        ensure!(self.authority.active(), "standby");
        let id = conn.remote_id();
        let session = conn.stable_id();
        let (mut tx, rx) = timeout(HEARTBEAT, conn.accept_bi()).await??;
        let mut rx = input(rx);
        let Frame::Join {
            name,
            secret,
            hints,
        } = timeout(HEARTBEAT, read(&mut rx)).await??
        else {
            bail!("expected join")
        };
        let mut updates;
        {
            let mut table = self.table.lock().await;
            let authorized = match self.authority.mode {
                Enrollment::Shared => secret == self.mesh.secret,
                Enrollment::Invite => self.authority.book().authorized(id, Some(&name), &secret),
            };
            if !authorized
                || hints
                    .relay
                    .as_ref()
                    .is_some_and(|r| !self.mesh.origins.contains(r))
                || table
                    .join(Member { id, name, hints }, session, Instant::now())
                    .is_err()
            {
                drop(table);
                send(&mut tx, Frame::Rejected).await?;
                tx.finish()?;
                let _ = timeout(HEARTBEAT, tx.stopped()).await;
                bail!("join rejected for {id}");
            }
            updates = self.updates.subscribe();
            self.publish(&table);
        }
        log::info!("joined id={id}");
        let feed = async {
            let mut catalogs = self.authority.templates.subscribe();
            let mut stream = conn.open_uni().await?;
            loop {
                let current = catalogs.borrow_and_update().clone();
                if let Some(catalog) = current {
                    ensure!(
                        self.table.lock().await.current(id, session),
                        "session withdrawn: {id}"
                    );
                    ensure!(
                        !self
                            .authority
                            .book()
                            .devices
                            .get(&id)
                            .is_some_and(|d| d.revoked),
                        "device revoked"
                    );
                    let mut bytes = serde_json::to_vec(&catalog)?;
                    bytes.push(b'\n');
                    timeout(HEARTBEAT, stream.write_all(&bytes)).await??;
                }
                catalogs.changed().await?;
            }
        };
        let membership = async {
            loop {
                tokio::select! {
                    update = updates.recv() => {
                        let roster = update?;
                        if self.authority.book().devices.get(&id).is_some_and(|d| d.revoked) {
                            send(&mut tx, Frame::Revoked).await?;
                            tx.finish()?;
                            let _ = timeout(HEARTBEAT, tx.stopped()).await;
                            return Ok(());
                        }
                        ensure!(self.table.lock().await.current(id, session), "session withdrawn: {id}");
                        send(&mut tx, Frame::Roster(roster)).await?;
                    }
                    frame = read(&mut rx) => match frame? {
                        Frame::Heartbeat(hints) => {
                            ensure!(hints.relay.as_ref().is_none_or(|r| self.mesh.origins.contains(r)), "untrusted relay");
                            {
                                let mut table = self.table.lock().await;
                                if table.heartbeat(id, session, hints, Instant::now())? {
                                    self.publish(&table);
                                }
                            }
                            send(&mut tx, Frame::Pong).await?;
                        }
                        Frame::Leave => {
                            let mut table = self.table.lock().await;
                            if table.leave(id, session) {
                                self.publish(&table);
                            }
                            return Ok(());
                        }
                        _ => bail!("expected heartbeat or leave"),
                    }
                }
            }
        };
        // A queued table lock in either loop must keep getting polled while the other waits.
        tokio::select! {
            result = feed => result,
            result = membership => result,
        }
    }
}

#[cfg(test)]
#[tokio::test]
async fn catalog_waiter_does_not_block_roster() -> Result<()> {
    use iroh::{EndpointAddr, endpoint::presets::Minimal};

    let server = Endpoint::builder(Minimal)
        .bind_addr("127.0.0.1:0")?
        .alpns(vec![ALPN.to_vec()])
        .bind()
        .await?;
    let peer = Endpoint::builder(Minimal)
        .bind_addr("127.0.0.1:0")?
        .bind()
        .await?;
    let addr = EndpointAddr::new(server.id()).with_ip_addr(server.bound_sockets()[0]);
    let (client, incoming) = tokio::join!(peer.connect(addr, ALPN), async {
        server.accept().await.unwrap().await
    });
    let client = client?;
    let (mut tx, rx) = client.open_bi().await?;
    let mut rx = input(rx);
    let root = tempfile::tempdir()?;
    let auth = Authority::open(Enrollment::Shared, None, None, Some(root.path().into()))?;
    auth.activate();
    let mesh = Mesh {
        origins: vec!["https://server:8443/".parse()?],
        secret: "private".into(),
    };
    send(
        &mut tx,
        Frame::Join {
            name: "peer".into(),
            secret: mesh.secret.clone(),
            hints: hints(&peer),
        },
    )
    .await?;
    let dir = Directory::new(
        &server,
        Arc::new(mesh),
        Arc::new(auth),
        watch::channel(None).0,
    );
    let serving = dir.accept(incoming?);
    tokio::pin!(serving);
    tokio::select! {
        result = &mut serving => bail!("join stopped: {result:?}"),
        first = timeout(HEARTBEAT, read(&mut rx)) => assert!(matches!(first??, Frame::Roster(_))),
    }

    // Force the catalog to queue first, then make the roster branch ready.
    let locked = dir.table.lock().await;
    dir.authority.templates.send_replace(Some(Arc::default()));
    assert!(futures_util::poll!(&mut serving).is_pending());
    dir.publish(&locked);
    assert!(futures_util::poll!(&mut serving).is_pending());
    drop(locked);

    let receive = async {
        let mut feed = input(client.accept_uni().await?);
        assert_eq!(feed.next().await.unwrap()?, "{}");
        assert!(matches!(read(&mut rx).await?, Frame::Roster(_)));
        Ok(())
    };
    tokio::select! {
        result = serving => bail!("membership stopped: {result:?}"),
        result = timeout(HEARTBEAT, receive) => result?,
    }
}

async fn join(
    endpoint: &Endpoint,
    mesh: &Mesh,
    name: &str,
    origin: &RelayUrl,
    routes: &Publisher,
) -> Result<(Connection, SendStream, Input)> {
    let server = match relay::bootstrap(endpoint, mesh, origin).await? {
        Bootstrap::Ready(addr) => addr,
        Bootstrap::Unauthorized => bail!("bootstrap unauthorized"),
        Bootstrap::Revoked => {
            revoke_self(routes, origin, endpoint.id());
            bail!("device revoked")
        }
    };
    let id = server.id;
    let conn = endpoint.connect(server, ALPN).await?;
    ensure!(conn.remote_id() == id, "control identity mismatch");
    let (mut tx, rx) = conn.open_bi().await?;
    send(
        &mut tx,
        Frame::Join {
            name: name.to_owned(),
            secret: mesh.secret.clone(),
            hints: hints(endpoint),
        },
    )
    .await?;
    Ok((conn, tx, input(rx)))
}

fn revoke_self(routes: &Publisher, origin: &RelayUrl, id: EndpointId) {
    routes.send_replace(Some(Arc::new(Roster {
        relay: origin.clone(),
        members: vec![],
        rebuilding: false,
        policy: None,
        revoked: [id].into(),
    })));
}

async fn session(
    endpoint: &Endpoint,
    mesh: &Mesh,
    name: &str,
    origin: &RelayUrl,
    health: &Health,
    routes: &Publisher,
    catalog: &templates::Feed,
    attempt: &mut u32,
    stop: &CancellationToken,
) -> Result<()> {
    let (conn, mut tx, mut rx) = tokio::select! {
        _ = stop.cancelled() => return Ok(()),
        result = timeout(HEARTBEAT * 3, join(endpoint, mesh, name, origin, routes)) => result??,
    };
    let mut addr = endpoint.watch_addr();
    let mut clock = interval(HEARTBEAT);
    let mut joined = false;
    let feed = async {
        let mut stream = input(conn.accept_uni().await?);
        while let Some(line) = stream.next().await {
            catalog.send_replace(Some(Arc::new(templates::parse(line?.as_bytes())?)));
        }
        bail!("template feed ended")
    };
    tokio::pin!(feed);
    let mut last = tokio::time::Instant::now();
    loop {
        tokio::select! {
            _ = stop.cancelled() => {
                let _ = timeout(Duration::from_secs(1), async {
                    send(&mut tx, Frame::Leave).await?;
                    tx.finish()?;
                    tx.stopped().await?;
                    Ok::<_, anyhow::Error>(())
                }).await;
                return Ok(());
            }
            _ = tokio::time::sleep_until(last + HEARTBEAT * 3) => bail!("control timeout"),
            result = &mut feed, if joined => return result,
            _ = clock.tick(), if joined => send(&mut tx, Frame::Heartbeat(hints(endpoint))).await?,
            _ = addr.updated(), if joined => send(&mut tx, Frame::Heartbeat(hints(endpoint))).await?,
            frame = read(&mut rx) => {
                match frame? {
                    Frame::Roster(roster) => {
                        roster.validate(&mesh.origins, endpoint.id(), name)?;
                        ensure!(&roster.relay == origin, "unexpected control origin");
                        log::info!("roster members={} rebuilding={}", roster.members.len(), roster.rebuilding);
                        routes.send_replace(Some(roster));
                        *attempt = 0;
                        if !joined {
                            health.heartbeat(origin);
                        }
                        joined = true;
                    }
                    Frame::Pong if joined => health.heartbeat(origin),
                    Frame::Rejected => bail!("server rejected join"),
                    Frame::Revoked => {
                        revoke_self(routes, origin, endpoint.id());
                        bail!("device revoked")
                    }
                    _ => bail!("unexpected server frame"),
                }
                last = tokio::time::Instant::now();
            }
        }
    }
}

pub async fn follow(
    endpoint: Endpoint,
    mesh: Arc<Mesh>,
    name: String,
    routes: Publisher,
    catalog: templates::Feed,
    health: Arc<Health>,
    stop: CancellationToken,
) -> Result<()> {
    let mut attempt = 0;
    for origin in mesh.origins.iter().cycle() {
        let Err(e) = session(
            &endpoint,
            &mesh,
            &name,
            origin,
            &health,
            &routes,
            &catalog,
            &mut attempt,
            &stop,
        )
        .await
        else {
            break;
        };
        catalog.send_replace(None);
        health.lost(&e.to_string());
        if routes
            .borrow()
            .as_ref()
            .is_some_and(|v| v.revoked.contains(&endpoint.id()))
        {
            log::info!("control: device revoked");
            for relay in &mesh.origins {
                endpoint.remove_relay(relay).await;
            }
            stop.cancelled().await;
            break;
        }
        if mesh.origins.len() > 1 && attempt == 0 {
            endpoint.network_change().await;
        }
        let delay = retry(attempt, rand::random());
        attempt = attempt.saturating_add(1);
        log::info!("control: {e}; reconnecting in {delay:?}");
        tokio::select! {
            _ = stop.cancelled() => break,
            _ = sleep(delay) => (),
        }
    }
    Ok(())
}
