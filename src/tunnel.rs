#[cfg(windows)]
use std::os::windows::io::AsHandle;
use std::{
    fs::File,
    io::{self, Read, Write},
    process::Stdio,
    sync::Arc,
    time::{Duration, Instant},
};
#[cfg(unix)]
use std::{
    net::Shutdown,
    os::{fd::AsFd, unix::net as unix},
};

use anyhow::{Context, Result, anyhow, bail, ensure};
use iroh::{
    Endpoint, EndpointAddr, EndpointId,
    endpoint::{Connection, ConnectionError, RecvStream, SendStream, StoppedError},
};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    process::Command,
    task::JoinSet,
    time::timeout,
};
use tokio_util::sync::CancellationToken;

use crate::{
    config,
    discovery::Routes,
    health::{self, Health},
    ipc,
    roster::HEARTBEAT,
};

pub const ALPN: &[u8] = b"herdrd/hc/1";
pub const PING_ALPN: &[u8] = b"herdrd/ping/1";
pub const SOCKET: &str = "wrap.sock";
const SETUP: Duration = Duration::from_secs(10);
const OPEN: u8 = 1;
const READY: u8 = 2;
const REQUEST: &str = r#"sh -c 'p=$(command -v herdr-core) || p=$HOME/.local/bin/herdr-core; [ -x "$p" ] || { echo "herdr-core is not installed here" >&2; exit 127; }; exec "$p" connect'"#;

// Linux splice can hold hc's pipe lock while waiting on the socket for a reply.
fn forward(mut input: impl Read, mut output: impl Write) -> io::Result<()> {
    let mut buf = [0; 16384];
    loop {
        let n = input.read(&mut buf)?;
        if n == 0 {
            return Ok(());
        }
        output.write_all(&buf[..n])?;
    }
}

pub fn wrap(hex: &str, line: &str) -> Result<()> {
    ensure!(line == REQUEST, "expected hc 0.1.23 connection request");
    let id: EndpointId = hex.parse()?;
    ensure!(id.to_string() == hex, "expected full hex EndpointId");
    let dir = config::session_dir()?;
    #[cfg(unix)]
    let mut socket = unix::UnixStream::connect(dir.join(SOCKET))?;
    #[cfg(windows)]
    let mut socket = ipc::open(&dir, SOCKET)?;
    socket.write_all(id.as_bytes())?;
    #[cfg(windows)]
    let input = {
        let mut nonce = [0; 16];
        socket.read_exact(&mut nonce)?;
        ipc::open(&dir, &data_encoding::HEXLOWER.encode(&nonce))?
    };
    let mut ready = [0];
    socket
        .read_exact(&mut ready)
        .context("peer connection failed")?;
    ensure!(ready == [READY], "peer not ready");

    // A failed remote must end wrap even when the core still has stdin open.
    #[cfg(unix)]
    let mut input = socket.try_clone()?;
    #[cfg(unix)]
    std::thread::spawn(move || {
        let end = match forward(io::stdin().lock(), &mut input) {
            Ok(()) => Shutdown::Write,
            Err(_) => Shutdown::Both,
        };
        let _ = input.shutdown(end);
    });
    #[cfg(unix)]
    let out = File::from(io::stdout().as_fd().try_clone_to_owned()?);
    #[cfg(windows)]
    let out = {
        let stdin = File::from(io::stdin().as_handle().try_clone_to_owned()?);
        std::thread::spawn(move || {
            let _ = forward(stdin, input);
        });
        File::from(io::stdout().as_handle().try_clone_to_owned()?)
    };
    forward(socket, out)?;
    Ok(())
}

#[derive(Clone)]
pub struct Peer {
    pub endpoint: Endpoint,
    pub routes: Routes,
    pub stop: CancellationToken,
    pub trace_paths: bool,
    pub health: Arc<Health>,
}

fn clean_close(reason: &ConnectionError) -> bool {
    matches!(reason, ConnectionError::ApplicationClosed(close) if close.error_code == 0u32.into())
}

// Multipath may extend the idle timer. Count incoming packets, including keepalives.
async fn broken(conn: &Connection) -> bool {
    let mut received = conn.stats().udp_rx.datagrams;
    let mut missed = 0;
    while missed < 3 {
        tokio::select! {
            biased;
            reason = conn.closed() => return !clean_close(&reason),
            _ = tokio::time::sleep(HEARTBEAT) => (),
        }
        let current = conn.stats().udp_rx.datagrams;
        missed = if current == received { missed + 1 } else { 0 };
        received = current;
    }
    true
}

impl Peer {
    fn route(&self, id: EndpointId) -> Result<EndpointAddr> {
        ensure!(id != self.endpoint.id(), "cannot dial self");
        self.routes
            .borrow()
            .as_ref()
            .and_then(|r| r.route(self.endpoint.id(), id))
            .with_context(|| format!("no authorized route to {id}"))
    }

    fn authorize(&self, conn: &Connection) -> Result<()> {
        let id = conn.remote_id();
        if !self
            .routes
            .borrow()
            .as_ref()
            .is_some_and(|r| r.allows(id, self.endpoint.id()))
        {
            conn.close(1u32.into(), b"not authorized");
            bail!("denied id={id}");
        }
        Ok(())
    }

    pub async fn ping(&self, name: &str) -> Result<serde_json::Value> {
        let id = self
            .routes
            .borrow()
            .as_ref()
            .and_then(|v| v.members.iter().find(|m| m.name == name).map(|m| m.id))
            .context("unknown peer")?;
        timeout(SETUP, async {
            let conn = self.endpoint.connect(self.route(id)?, PING_ALPN).await?;
            ensure!(conn.remote_id() == id, "ping identity mismatch");
            self.route(id)?;
            let (mut tx, mut rx) = conn.open_bi().await?;
            let nonce = rand::random::<[u8; 16]>();
            let start = Instant::now();
            tx.write_all(&nonce).await?;
            tx.finish()?;
            ensure!(rx.read_to_end(nonce.len()).await? == nonce, "invalid echo");
            let elapsed = health::milliseconds(start.elapsed());
            self.route(id)?;
            let path = health::path(&conn).context("no selected ping path")?;
            Ok(serde_json::json!({"name": name, "id": id, "rtt_ms": elapsed, "path": path}))
        })
        .await
        .context("ping timeout")?
    }

    pub async fn echo(&self, conn: Connection) -> Result<()> {
        timeout(SETUP, async {
            self.authorize(&conn)?;
            let (mut tx, mut rx) = conn.accept_bi().await?;
            let nonce = rx.read_to_end(16).await?;
            ensure!(nonce.len() == 16, "invalid ping");
            self.authorize(&conn)?;
            tx.write_all(&nonce).await?;
            tx.finish()?;
            let _ = tx.stopped().await;
            Ok(())
        })
        .await
        .context("echo timeout")?
    }

    pub async fn listen(self, mut listener: ipc::Listener) -> Result<()> {
        let mut tasks = JoinSet::new();
        loop {
            tokio::select! {
                _ = self.stop.cancelled() => break,
                Some(done) = tasks.join_next() => done?,
                accepted = ipc::accept(&mut listener) => {
                    let socket = accepted?;
                    let peer = self.clone();
                    #[cfg(windows)]
                    let user = listener.user.clone();
                    tasks.spawn(async move {
                        if let Err(e) = peer.dial(socket, #[cfg(windows)] &user).await {
                            log::info!("wrap: {e}");
                        }
                    });
                }
            }
        }
        tasks.shutdown().await;
        Ok(())
    }

    async fn dial(&self, mut socket: ipc::Stream, #[cfg(windows)] user: &str) -> Result<()> {
        let (conn, tx, rx, reader, writer) = timeout(SETUP, async {
            let mut raw = [0; 32];
            socket.read_exact(&mut raw).await?;
            let id = EndpointId::from_bytes(&raw)?;
            let route = self.route(id)?;
            // Named pipes cannot half-close. Give stdin its own pipe so stdout can drain.
            #[cfg(windows)]
            let reader = ipc::upload(&mut socket, user).await?;
            let conn = self.endpoint.connect(route, ALPN).await?;
            ensure!(conn.remote_id() == id, "peer identity mismatch");
            let (mut tx, mut rx) = conn.open_bi().await?;
            tx.write_all(&[OPEN]).await?;
            ensure!(rx.read_u8().await? == READY, "peer not ready");
            self.route(id)?;
            socket.write_u8(READY).await?;
            if self.trace_paths {
                log::info!("opened id={id}");
            }
            #[cfg(unix)]
            let (reader, writer) = socket.into_split();
            #[cfg(windows)]
            let writer = socket;
            Ok::<_, anyhow::Error>((conn, tx, rx, reader, writer))
        })
        .await??;
        self.pump(&conn, tx, rx, reader, writer, true).await
    }

    pub async fn receive(&self, conn: Connection) -> Result<()> {
        let (mut tx, rx) = timeout(SETUP, async {
            let (tx, mut rx) = conn.accept_bi().await?;
            ensure!(rx.read_u8().await? == OPEN, "bad peer request");
            Ok::<_, anyhow::Error>((tx, rx))
        })
        .await??;
        self.authorize(&conn)?;
        let mut child = Command::new("hc")
            .arg("connect")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .kill_on_drop(true)
            .spawn()?;
        let reader = child.stdout.take().unwrap();
        let writer = child.stdin.take().unwrap();
        let result = async {
            tx.write_all(&[READY]).await?;
            self.pump(&conn, tx, rx, reader, writer, false).await
        }
        .await;
        if result.is_err() || self.stop.is_cancelled() {
            let _ = child.start_kill();
        }
        let status = child.wait().await?;
        result?;
        ensure!(status.success(), "hc connect: {status}");
        Ok(())
    }

    async fn pump(
        &self,
        conn: &Connection,
        mut tx: SendStream,
        mut rx: RecvStream,
        mut reader: impl AsyncRead + Unpin,
        mut writer: impl AsyncWrite + Unpin,
        outbound: bool,
    ) -> Result<()> {
        let id = conn.remote_id();
        let me = self.endpoint.id();
        let (from, to) = if outbound { (me, id) } else { (id, me) };
        self.health.track(conn, outbound);
        let mut routes = self.routes.clone();
        let upload = async {
            let mut buf = [0; 16384];
            loop {
                let n = reader.read(&mut buf).await?;
                if n == 0 {
                    break;
                }
                tx.write_all(&buf[..n]).await?;
                if outbound
                    && self.trace_paths
                    && let Some(path) = health::path(conn)
                {
                    log::info!("send id={id} selected={} bytes={n}", path.selected);
                }
            }
            tx.finish()?;
            match tx.stopped().await {
                Ok(None) => (),
                Err(StoppedError::ConnectionLost(reason)) if clean_close(&reason) => (),
                Ok(Some(_)) => bail!("peer stopped reading"),
                Err(e) => return Err(e.into()),
            }
            Ok::<_, anyhow::Error>(())
        };
        let download = async move {
            tokio::io::copy(&mut rx, &mut writer).await?;
            writer.shutdown().await?;
            Ok::<_, anyhow::Error>(())
        };
        let result = tokio::select! {
            result = async { tokio::try_join!(upload, download) } => result.map(|_| ()),
            _ = routes.wait_for(|view| !view.as_ref().is_some_and(|r| r.allows(from, to)))
                => Err(anyhow!("revoked id={id}")),
            _ = self.stop.cancelled() => Err(anyhow!("stopping")),
            // A clean close can race the final ACK while local output still needs draining.
            true = broken(conn) => Err(anyhow!("peer disconnected or silent: {id}")),
        };
        if result.is_err() {
            conn.close(1u32.into(), b"stream failed");
        }
        result
    }
}

// A caller with the address and its own Iroh key can bypass wrap and dial directly.
#[cfg(test)]
#[tokio::test]
async fn destination_enforces_direction() -> Result<()> {
    use crate::roster::Roster;
    use iroh::endpoint::presets::Minimal;

    let receiver = Endpoint::builder(Minimal)
        .bind_addr("127.0.0.1:0")?
        .alpns(vec![ALPN.to_vec(), PING_ALPN.to_vec()])
        .bind()
        .await?;
    let caller = Endpoint::builder(Minimal)
        .bind_addr("127.0.0.1:0")?
        .bind()
        .await?;
    let (alpha, bravo) = (receiver.id(), caller.id());
    let view: Roster = serde_json::from_value(serde_json::json!({
        "relay": "https://server:8443/", "rebuilding": false, "revoked": [],
        "members": [
            {"name": "alpha", "id": alpha, "hints": {"addresses": []}},
            {"name": "bravo", "id": bravo, "hints": {"addresses": []}}
        ],
        "policy": {"allow": [{"from": "alpha", "to": "bravo"}]}
    }))?;
    view.validate(std::slice::from_ref(&view.relay), alpha, "alpha")?;
    assert!(view.allows(alpha, bravo));
    let (_publish, routes) = tokio::sync::watch::channel(Some(Arc::new(view)));
    let peer = Peer {
        endpoint: receiver.clone(),
        routes,
        stop: CancellationToken::new(),
        trace_paths: false,
        health: Arc::new(Health::default()),
    };
    let addr = EndpointAddr::new(alpha).with_ip_addr(receiver.bound_sockets()[0]);
    for alpn in [ALPN, PING_ALPN] {
        let (client, server) = tokio::join!(caller.connect(addr.clone(), alpn), async {
            receiver.accept().await.unwrap().await
        });
        let client = client?;
        let (mut tx, mut rx) = client.open_bi().await?;
        let denied = if alpn == ALPN {
            tx.write_all(&[OPEN]).await?;
            peer.receive(server?).await
        } else {
            tx.write_all(&[0; 16]).await?;
            tx.finish()?;
            peer.echo(server?).await
        };
        assert_eq!(
            denied.unwrap_err().to_string(),
            format!("denied id={bravo}")
        );
        assert!(timeout(SETUP, rx.read_u8()).await?.is_err());
    }
    Ok(())
}
