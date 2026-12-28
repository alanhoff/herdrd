use std::{
    collections::{HashMap, VecDeque},
    sync::{Arc, Mutex},
    time::Duration,
};

use anyhow::{Context, Result, bail, ensure};
use data_encoding::BASE64;
use futures_util::{SinkExt, StreamExt};
use http::{StatusCode, header};
use http_body_util::Full;
use hyper::upgrade::Upgraded;
use hyper_util::rt::TokioIo;
use iroh_relay::server::http_server::BytesBody;
use serde::Deserialize;
use serde_json::{Value, json};
use sha1::{Digest, Sha1};
use tokio::{
    sync::{Semaphore, mpsc},
    time::timeout,
};
use tokio_util::{sync::CancellationToken, task::TaskTracker};
use tokio_websockets::{Limits, Message, ServerBuilder, WebSocketStream};

use super::{
    Session,
    core::{self, Core, Fault, text},
    terminal, transfer,
};
use crate::{
    admin::Live,
    config,
    registry::{Bindings, Pin, Target},
    roster::terminal_id,
};

pub(super) type Socket = WebSocketStream<TokioIo<Upgraded>>;
const MIB: usize = 1024 * 1024;

pub struct Workspace {
    pub(super) bindings: Bindings,
    live: Arc<Mutex<Live>>,
    pub(super) stop: CancellationToken,
    pub(super) tasks: TaskTracker,
    permits: Arc<Semaphore>,
    viewers: Mutex<HashMap<String, Vec<Viewer>>>,
    receipts: Mutex<Receipts>,
    pub(super) jobs: Arc<transfer::Jobs>,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Viewer {
    Observe,
    Interactive,
    Sending,
}

pub(super) struct Viewing<'a>(&'a Workspace, String, Viewer);
impl Drop for Viewing<'_> {
    fn drop(&mut self) {
        let mut viewers = self.0.viewers.lock().unwrap();
        let list = viewers.get_mut(&self.1).unwrap();
        list.swap_remove(list.iter().position(|&v| v == self.2).unwrap());
        if list.is_empty() {
            viewers.remove(&self.1);
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    id: String,
    target: Option<Target>,
    action: String,
    params: Value,
    workspace: Option<String>,
}

#[derive(Default)]
struct Receipts {
    entries: HashMap<String, Receipt>,
    finished: VecDeque<String>,
    size: usize,
}

struct Receipt {
    target: Target,
    destination: Option<Target>,
    digest: blake3::Hash,
    answer: Option<Arc<String>>,
}

impl Receipts {
    fn lookup(
        &self,
        hub: &Workspace,
        id: &str,
        target: &Target,
        digest: Option<blake3::Hash>,
    ) -> Result<Arc<String>> {
        let entry = self
            .entries
            .get(id)
            .with_context(|| Fault::Unknown("Receipt unavailable.".into()))?;
        ensure!(
            entry.target.endpoint == target.endpoint
                && entry.target.core == target.core
                && digest.is_none_or(|hash| hash == entry.digest),
            "Operation ID conflict"
        );
        if let Some(other) = &entry.destination {
            hub.pin(&hub.bindings.current(other)?, false)?;
        }
        Ok(entry
            .answer
            .clone()
            .unwrap_or_else(|| Arc::new(json!({"id":id,"pending":true}).to_string())))
    }

    fn finish(&mut self, id: &str, destination: Option<Target>, answer: Arc<String>) {
        self.size += answer.len();
        let receipt = self.entries.get_mut(id).unwrap();
        receipt.destination = destination;
        receipt.answer = Some(answer);
        self.finished.push_back(id.to_owned());
        while self.finished.len() > 256 || self.size > 64 * MIB {
            if let Some(key) = self.finished.pop_front() {
                self.size -= self.entries.remove(&key).unwrap().answer.unwrap().len();
            }
        }
    }
}

impl Workspace {
    pub fn new(
        bindings: Bindings,
        live: Arc<Mutex<Live>>,
        operator: Option<blake3::Hash>,
        stop: CancellationToken,
        tasks: TaskTracker,
    ) -> Result<Arc<Self>> {
        let owner = operator.map_or_else(|| "shared".to_owned(), |h| h.to_hex().to_string());
        let dir = config::session_dir()?
            .join("transfers")
            .join(bindings.me.to_string())
            .join(owner);
        Ok(Arc::new(Self {
            bindings,
            live,
            tasks,
            stop,
            permits: Arc::new(Semaphore::new(24)),
            viewers: Mutex::default(),
            receipts: Mutex::default(),
            jobs: Arc::new(transfer::Jobs::new(dir)),
        }))
    }

    pub(super) fn active(&self) -> bool {
        !self.stop.is_cancelled()
            && self
                .live
                .lock()
                .unwrap()
                .operator
                .as_ref()
                .is_some_and(|op| {
                    op.endpoint.id() == self.bindings.me
                        && op.peer.is_some()
                        && op.directory.as_ref().is_some_and(|d| d.authority.active())
                })
    }

    pub(super) fn pin(&self, target: &Target, connect: bool) -> Result<Pin> {
        ensure!(self.active(), "Requires the active named hub");
        if target.endpoint != self.bindings.me {
            let op = self
                .live
                .lock()
                .unwrap()
                .operator
                .clone()
                .context("Hub unavailable")?;
            ensure!(
                !op.directory
                    .as_ref()
                    .context("No directory")?
                    .authority
                    .book()
                    .devices
                    .get(&target.endpoint)
                    .is_some_and(|d| d.revoked),
                "Machine revoked"
            );
        }
        self.bindings.pin(target, connect)
    }

    pub(super) fn viewing(&self, key: String, mode: Viewer) -> Result<Viewing<'_>> {
        let mut viewers = self.viewers.lock().unwrap();
        let list = viewers.entry(key.clone()).or_default();
        ensure!(
            !list.contains(&Viewer::Sending),
            "Waiting for program. Delivery can still occur."
        );
        ensure!(
            mode != Viewer::Sending || list.is_empty(),
            "Detach before sending text or keys."
        );
        list.push(mode);
        Ok(Viewing(self, key, mode))
    }

    async fn execute(self: &Arc<Self>, req: &Request, session: &Session) -> Result<Value> {
        ensure!(session.valid() && self.active(), "Access expired");
        if req.action == "targets" {
            let core = Core::open().await?;
            let mut peers = self.bindings.peers();
            let hello = &core.hello;
            peers.insert(0, json!({"target":core.local(self.bindings.me), "name":self.bindings.local_name().context("Waiting for roster")?,
                "host":hello["core"]["name"], "persistent":hello["keeps_running_after_logout"], "version":hello["version"], "state":"connected","local":true}));
            return Ok(json!(peers));
        }
        if req.action.starts_with("transfer.") {
            return transfer::action(
                self,
                session,
                &req.action,
                req.target.as_ref(),
                &req.params,
                &req.id,
            )
            .await;
        }
        let pin = self.pin(
            req.target.as_ref().context("Choose a machine")?,
            req.action == "connect",
        )?;
        let key = || {
            view_key(
                req.workspace.as_deref(),
                &pin,
                text(&req.params, "terminal")?,
            )
        };
        let _sending = if matches!(req.action.as_str(), "send" | "keys") {
            Some(self.viewing(key()?, Viewer::Sending)?)
        } else {
            None
        };
        let interactive = if req.action == "put"
            || req.action == "read" && req.params["lines"].as_u64().unwrap_or(0) > 0
        {
            self.viewers
                .lock()
                .unwrap()
                .get(&key()?)
                .is_some_and(|views| views.contains(&Viewer::Interactive))
        } else {
            false
        };
        ensure!(
            req.action != "put" || interactive,
            "Take control before sending a file"
        );
        let mut core = Core::open().await?;
        let (action, params) = if req.action == "update" {
            ensure!(pin.name.is_some(), "Use server update for the hub");
            // hc resolves argv[0] as an agent template before searching PATH.
            ("run", json!({"line":"herdrd update","keep":true}))
        } else {
            (req.action.as_str(), req.params.clone())
        };
        tokio::select! {
            biased;
            _ = pin.invalidated(), if req.action != "connect" => bail!(Fault::Unknown("Machine disconnected.".into())),
            answer = core.action(&pin, action, &req.id, params, interactive) => answer,
        }
    }

    fn tracked(action: &str) -> bool {
        matches!(
            action,
            "run"
                | "update"
                | "exec"
                | "label"
                | "keep"
                | "send"
                | "keys"
                | "interrupt"
                | "kill"
                | "remove"
                | "put"
                | "edit"
                | "overwrite"
                | "file.rename"
                | "file.delete"
                | "file.mkdir"
                | "file.create"
                | "save"
                | "connect"
                | "transfer.begin"
                | "transfer.resume"
                | "transfer.cancel"
                | "transfer.pause"
        )
    }

    pub(super) async fn invoke(
        self: &Arc<Self>,
        action: &str,
        target: Option<Target>,
        operation: Option<&str>,
        params: Value,
    ) -> Result<Value> {
        let id = match operation {
            Some(id) if valid_id(id) => id.to_string(),
            None if !Self::tracked(action) && action != "receipt" => {
                format!("{:032x}", rand::random::<u128>())
            }
            _ => bail!("Provide operation_id: 32 lowercase hexadecimal digits"),
        };
        let digest = blake3::hash(&serde_json::to_vec(&(action, &target, &params))?);
        let req = Request {
            id,
            action: action.into(),
            target,
            params,
            workspace: Some("0".repeat(32)),
        };
        let permit = self
            .permits
            .clone()
            .try_acquire_owned()
            .context("Hub busy")?;
        let session = Session::default();
        let cancel = session.logout.clone().drop_guard();
        let (tx, mut rx) = mpsc::channel(2);
        let hub = self.clone();
        self.tasks.spawn(async move {
            let _permit = permit;
            hub.dispatch(req, digest, session, tx).await;
        });
        let mut last = None;
        while let Some(answer) = rx.recv().await {
            last = Some(answer);
        }
        cancel.disarm();
        let reply: Value = serde_json::from_str(&last.context("Hub stopped; outcome unknown")?)?;
        if let Some(error) = reply["error"].as_str() {
            ensure!(
                reply["uncertain"] != true,
                "Outcome unknown: {error}. Do not retry automatically."
            );
            bail!("{error}");
        }
        Ok(if reply["pending"] == true {
            reply
        } else {
            reply["result"].clone()
        })
    }

    async fn dispatch(
        self: Arc<Self>,
        req: Request,
        digest: blake3::Hash,
        session: Session,
        tx: mpsc::Sender<Arc<String>>,
    ) {
        let id = &req.id;
        let failure = |e: anyhow::Error| {
            json!({
                "id":id, "error":e.to_string(),
                "uncertain":matches!(e.downcast_ref::<Fault>(), Some(Fault::Unknown(_)))
            })
        };
        let ticket = Self::tracked(&req.action);
        let result = async {
            ensure!(self.active() && session.valid(), "Access expired");
            if ticket || req.action == "receipt" {
                let target = req.target.as_ref().context("Choose a machine")?;
                if req.action == "receipt" {
                    self.pin(target, false)?;
                    return self.receipts.lock().unwrap().lookup(&self,id, target, None);
                }
                {
                    let mut receipts = self.receipts.lock().unwrap();
                    if receipts.entries.contains_key(id) {
                        self.pin(target, req.action == "connect")?;
                        return receipts.lookup(&self,id, target, Some(digest));
                    }
                    receipts.entries.insert(id.clone(), Receipt { target: target.clone(), destination:None, digest, answer: None });
                }
                let _ = tx.try_send(Arc::new(json!({"id":id,"pending":true}).to_string()));
            }
            let response = tokio::select! {
                biased;
                _ = self.stop.cancelled() => return Err(anyhow::anyhow!("Hub stopped")),
                _ = session.ended() => Err(Fault::Unknown("Session ended.".into()).into()),
                v = timeout(Duration::from_secs(625), self.execute(&req, &session)) => v.unwrap_or_else(|_| Err(Fault::Unknown("Deadline exceeded.".into()).into())),
            };
            let destination=if req.action.starts_with("transfer.") {
                response.as_ref().ok().and_then(|v| serde_json::from_value(v["to"]["target"].clone()).ok())
            } else {None};
            let answer = Arc::new(match response {
                Ok(v) => json!({"id":id,"result":v}),
                Err(e) => failure(e),
            }.to_string());
            if ticket { self.receipts.lock().unwrap().finish(id, destination,answer.clone()); }
            Ok(answer)
        }.await;
        let message = result.unwrap_or_else(|e| Arc::new(failure(e).to_string()));
        if session.valid() && self.active() {
            let _ = timeout(Duration::from_secs(5), tx.send(message)).await;
        }
    }

    async fn control(self: &Arc<Self>, ws: &mut Socket, session: &Session) -> Result<()> {
        let (tx, mut rx) = mpsc::channel::<Arc<String>>(8);
        loop {
            tokio::select! {
                value = rx.recv() => {
                    let value = value.unwrap();
                    if value.len() <= 4 * MIB {
                        send(ws,Message::text((*value).clone())).await?;
                    } else {
                        for part in value.as_bytes().chunks(MIB) { send(ws, Message::binary(part.to_vec())).await?; }
                        send_json(ws,json!({"end":true})).await?;
                    }
                }
                input = ws.next() => {
                    let input = input.context("Closed")??;
                    if input.is_close() { return Ok(()); }
                    if input.is_ping() || input.is_pong() { continue; }
                    let line = input.as_text().context("Expected action")?;
                    if line == "ping" { send(ws,Message::text("pong")).await?; continue; }
                    let req: Request = serde_json::from_str(line)?;
                    ensure!(valid_id(&req.id) && session.valid() && self.active(), "Invalid request");
                    let Ok(permit) = self.permits.clone().try_acquire_owned() else {
                        send_json(ws,json!({"id":req.id,"error":"Hub busy. Try again."})).await?;
                        continue;
                    };
                    let (hub,session,tx) = (self.clone(),session.clone(),tx.clone());
                    let digest = blake3::hash(line.as_bytes());
                    self.tasks.spawn(async move {
                        let _permit = permit;
                        hub.dispatch(req,digest,session,tx).await;
                    });
                }
            }
        }
    }

    fn event(
        &self,
        core: &Core,
        address: &str,
        kind: &str,
        data: &Value,
        seq: u64,
    ) -> Option<Value> {
        let target = if core::belongs(address, None) {
            core.local(self.bindings.me)
        } else {
            let entry = self
                .bindings
                .peers()
                .into_iter()
                .find(|m| core::belongs(address, m["name"].as_str()))?;
            serde_json::from_value(entry["target"].clone()).ok()?
        };
        self.pin(&target, false).ok()?;
        Some(
            json!({"seq":seq,"target":target,"type":kind,"address":address,
            "status":if kind=="turn" {&data["state"]}else{&data["status"]["state"]},
            "title":data["title"],"labels":data["labels"],"code":data["exit_code"],"turn":data["turn"]}),
        )
    }

    async fn events(&self, ws: &mut Socket) -> Result<()> {
        let mut core = Core::open().await?;
        let baseline = |c: &Core, kind: &str, seq: u64, snapshot: &Value| {
            let facts: Vec<_> = snapshot["terminals"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|t| self.event(c, t["address"].as_str()?, "created", t, seq))
                .collect();
            json!({"type":kind,"seq":seq,"facts":facts})
        };
        let initial = core.request("events.subscribe", json!({})).await?;
        let mut seq = initial["seq"].as_u64().unwrap_or_default();
        send_json(ws, baseline(&core, "sync", seq, &initial)).await?;
        loop {
            tokio::select! {
                input = ws.next() => {
                    let msg = input.context("Closed")??;
                    if msg.is_close() { return Ok(()); }
                    if msg.as_text() == Some("ping") { send(ws, Message::text("pong")).await?; }
                }
                v = core.next() => {
                    let v = v?;
                    let p = &v["params"];
                    let current = p["seq"].as_u64().context("Missing event sequence")?;
                    match v["method"].as_str() {
                        Some("missed") => { seq = current; send_json(ws,baseline(&core,"missed",seq,p)).await?; }
                        Some("event") if current > seq => {
                            seq = current;
                            let Some(address) = p["terminal"].as_str() else {continue};
                            let Some(kind)=p["type"].as_str() else {continue};
                            if !matches!(kind,"size"|"foreground") && let Some(event)=self.event(&core,address,kind,&p["data"],seq) {
                                send_json(ws,event).await?;
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
    }

    // terminal.put is one bounded hc request. Keep the file out of browser JS memory.
    async fn attachment(
        self: &Arc<Self>,
        ws: &mut Socket,
        session: &Session,
        start: Value,
    ) -> Result<()> {
        let _permit = self.permits.try_acquire().context("Hub busy")?;
        let target = serde_json::from_value(start["target"].clone())?;
        let pin = self.pin(&target, false)?;
        let id = text(&start, "id")?;
        ensure!(valid_id(id), "Invalid attachment ID");
        let workspace = text(&start, "workspace")?;
        let key = view_key(Some(workspace), &pin, text(&start, "terminal")?)?;
        let active = || {
            self.viewers
                .lock()
                .unwrap()
                .get(&key)
                .is_some_and(|v| v.contains(&Viewer::Interactive))
        };
        let name = text(&start, "name")?;
        ensure!(
            !name.contains(['/', '\\', '\0']) && !matches!(name, "." | ".."),
            "Invalid attachment name"
        );
        let size = start["size"]
            .as_u64()
            .filter(|v| *v <= 8_000_000)
            .context("Terminal files must be at most 8 MB")? as usize;
        let mut bytes = Vec::new();
        while bytes.len() < size {
            ensure!(
                self.active() && pin.valid() && active(),
                "Take control before sending a file"
            );
            let length = (size - bytes.len()).min(MIB);
            send_json(ws, json!({"offset":bytes.len(),"length":length,"id":id})).await?;
            let reply = timeout(Duration::from_secs(30), receive(ws)).await??;
            let data = timeout(Duration::from_secs(30), ws.next())
                .await?
                .context("Disconnected")??;
            ensure!(
                data.is_binary()
                    && data.as_payload().len() == length
                    && reply["id"] == id
                    && reply["offset"] == bytes.len()
                    && reply["digest"] == super::local::hash(data.as_payload()),
                "Invalid attachment range"
            );
            bytes.extend_from_slice(data.as_payload());
        }
        let params = json!({"terminal":start["terminal"],"name":name,"data":BASE64.encode(&bytes)});
        let digest = blake3::hash(&serde_json::to_vec(&params)?);
        let req = Request {
            id: id.to_owned(),
            target: Some(target),
            action: "put".into(),
            workspace: Some(workspace.into()),
            params,
        };
        let (tx, mut rx) = mpsc::channel(2);
        self.clone()
            .dispatch(req, digest, session.clone(), tx)
            .await;
        while let Some(answer) = rx.recv().await {
            send(ws, Message::text((*answer).clone())).await?;
        }
        Ok(())
    }

    async fn serve(self: &Arc<Self>, ws: &mut Socket, session: &Session) -> Result<()> {
        let start = timeout(Duration::from_secs(10), receive(ws)).await??;
        ensure!(self.active() && session.valid(), "Requires the active hub");
        match text(&start, "kind")? {
            "control" => self.control(ws, session).await,
            "events" => self.events(ws).await,
            "viewer" => terminal::view(self, ws, start).await,
            "attachment" => self.attachment(ws, session, start).await,
            "transfer" => transfer::stream(self, session, ws, start).await,
            _ => bail!("Unknown stream"),
        }
    }
}

pub(super) fn valid_id(id: &str) -> bool {
    id.len() == 32
        && id
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

pub(super) fn view_key(workspace: Option<&str>, pin: &Pin, terminal: &str) -> Result<String> {
    let id = workspace
        .filter(|s| valid_id(s))
        .context("Missing workspace")?;
    ensure!(terminal_id(terminal), "Invalid terminal address");
    Ok(format!(
        "{id}/{}/{}/{}",
        pin.target.endpoint, pin.target.core, terminal
    ))
}

pub(super) async fn send(ws: &mut Socket, message: Message) -> Result<()> {
    timeout(Duration::from_secs(10), ws.send(message)).await??;
    Ok(())
}

pub(super) async fn send_json(ws: &mut Socket, value: Value) -> Result<()> {
    send(ws, Message::text(value.to_string())).await
}

pub(super) async fn receive(ws: &mut Socket) -> Result<Value> {
    let msg = ws.next().await.context(Fault::Paused("Closed"))??;
    ensure!(!msg.is_close(), Fault::Paused("Browser connection closed"));
    Ok(serde_json::from_str(
        msg.as_text().context("Expected JSON")?,
    )?)
}

pub(super) fn upgrade(
    mut req: http::Request<hyper::body::Incoming>,
    hub: Arc<Workspace>,
    session: Session,
) -> super::Response {
    let headers = req.headers();
    if !hub.active() {
        return super::empty(StatusCode::SERVICE_UNAVAILABLE);
    }
    let has = |name, word: &str| {
        headers
            .get_all(name)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .any(|v| {
                v.split(',')
                    .any(|part| part.trim().eq_ignore_ascii_case(word))
            })
    };
    let Some(key) = headers.get(header::SEC_WEBSOCKET_KEY) else {
        return super::empty(StatusCode::BAD_REQUEST);
    };
    if !has(header::CONNECTION, "upgrade")
        || !has(header::UPGRADE, "websocket")
        || headers
            .get(header::SEC_WEBSOCKET_VERSION)
            .is_none_or(|v| v != "13")
        || !BASE64.decode(key.as_bytes()).is_ok_and(|k| k.len() == 16)
    {
        return super::empty(StatusCode::BAD_REQUEST);
    }
    let accept = BASE64.encode(
        &Sha1::new()
            .chain_update(key.as_bytes())
            .chain_update(b"258EAFA5-E914-47DA-95CA-C5AB0DC85B11")
            .finalize(),
    );
    let upgraded = hyper::upgrade::on(&mut req);
    let app = hub.clone();
    hub.tasks.spawn(async move {
        let Ok(Ok(io)) = timeout(Duration::from_secs(10), upgraded).await else {
            return;
        };
        let mut ws = ServerBuilder::new()
            .limits(Limits::default().max_payload_len(Some(8 * MIB)))
            .serve(TokioIo::new(io));
        tokio::select! {
            biased;
            _ = app.stop.cancelled() => {}
            _ = session.ended() => {}
            result = app.serve(&mut ws, &session) => {
                if let Err(error) = result {
                    let _ = send_json(&mut ws,json!({"error":error.to_string()})).await;
                }
            }
        }
        let _ = timeout(Duration::from_secs(1), ws.close()).await;
    });
    Ok(http::Response::builder()
        .status(StatusCode::SWITCHING_PROTOCOLS)
        .header(header::UPGRADE, "websocket")
        .header(header::CONNECTION, "Upgrade")
        .header(header::SEC_WEBSOCKET_ACCEPT, accept)
        .body::<BytesBody>(Box::new(Full::default()))?)
}
