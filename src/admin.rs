use std::{
    io::Read,
    process::ExitCode,
    sync::{Arc, Mutex},
    time::Duration,
};

use anyhow::{Context, Result, bail};
use clap::Subcommand;
use futures_util::StreamExt;
use iroh::Endpoint;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    task::JoinSet,
    time::timeout,
};
use tokio_util::{
    codec::{FramedRead, LinesCodec},
    sync::CancellationToken,
};

use crate::{
    config,
    discovery::Directory,
    health::{self, Health},
    ipc, templates,
    tunnel::Peer,
};

pub const SOCKET: &str = "operator.sock";
const LIMIT: Duration = Duration::from_secs(15);

pub(crate) fn expiry(input: &str) -> Result<u64, String> {
    let invalid = "use a positive duration such as 30s, 10m, 2h or 1d";
    let scale = match input.as_bytes().last() {
        Some(b's') => 1,
        Some(b'm') => 60,
        Some(b'h') => 3600,
        Some(b'd') => 86400,
        _ => return Err(invalid.into()),
    };
    input[..input.len() - 1]
        .parse::<u64>()
        .ok()
        .and_then(|n| n.checked_mul(scale))
        .filter(|&s| s > 0)
        .ok_or_else(|| invalid.into())
}

#[derive(Subcommand, Serialize, Deserialize)]
pub enum Request {
    #[command(skip)]
    Service,
    /// Manage the active server's shared hc templates.
    #[command(subcommand)]
    Templates(templates::Command),
    /// Issue a single-use invitation on the active server. Protect its stdout.
    Invite {
        #[arg(long, default_value="10m", value_parser=expiry)]
        expires: u64,
        #[arg(long)]
        name: Option<String>,
    },
    /// List active, offline and revoked machines on the server.
    Members {
        #[arg(long)]
        json: bool,
    },
    /// Permanently revoke an enrolled name or full EndpointId.
    Revoke { target: String },
    /// Inspect the local daemon, control session and live peer paths.
    Status {
        #[arg(long)]
        json: bool,
    },
    /// Measure a round trip to an authorized peer without starting hc.
    Ping {
        name: String,
        #[arg(long)]
        json: bool,
    },
    /// Check the control connection, relay and local registry.
    Doctor {
        #[arg(long)]
        json: bool,
    },
}

#[derive(Serialize, Deserialize)]
pub struct Reply {
    ok: bool,
    pub result: Value,
}

fn print_status(status: &Value) {
    println!(
        "{} {}   {}   {}",
        status["role"].as_str().unwrap(),
        status["name"].as_str().unwrap_or("-"),
        status["id"].as_str().unwrap(),
        if status["healthy"] == true {
            "healthy"
        } else {
            "degraded"
        }
    );
    let control = &status["control"];
    if let Some(connected) = control["connected"].as_bool() {
        print!(
            "control: {} {}",
            if connected {
                "connected"
            } else {
                "disconnected"
            },
            control["origin"].as_str().unwrap_or("-")
        );
        if let Some(age) = control["last_heartbeat_secs"].as_f64() {
            print!("  last heartbeat {age:.1}s ago");
        }
        println!();
    }
    for relay in status["network"]["relays"].as_array().unwrap() {
        let state = if relay["connected"] == true {
            "connected"
        } else if relay["denied"] == true {
            "denied"
        } else if relay["incompatible"] == true {
            "incompatible"
        } else {
            "disconnected"
        };
        println!("relay: {state} {}", relay["url"].as_str().unwrap());
    }
    let qad = &status["network"]["qad"];
    println!(
        "QAD: IPv4 {}  IPv6 {}",
        qad["ipv4"].as_str().unwrap_or("-"),
        qad["ipv6"].as_str().unwrap_or("-")
    );
    for peer in status["peers"].as_array().unwrap() {
        println!(
            "{} {}",
            peer["name"].as_str().unwrap(),
            peer["id"].as_str().unwrap()
        );
        for (direction, permission) in [("outbound", "can_dial"), ("inbound", "can_accept")] {
            let path = &peer[direction];
            if peer[permission] != true {
                println!("  {direction}: denied");
            } else if let Some(kind) = path["selected"].as_str() {
                println!(
                    "  {direction}: {kind} {}  {:.2} ms",
                    path["address"].as_str().unwrap(),
                    path["rtt_ms"].as_f64().unwrap()
                );
            } else {
                println!("  {direction}: unknown");
            }
        }
    }
    for problem in status["issues"].as_array().unwrap() {
        println!("! {}", problem.as_str().unwrap());
    }
}

pub fn query(request: &Request) -> Result<Reply> {
    let exchange = async {
        let mut socket = ipc::connect(&config::state()?, SOCKET)
            .await
            .context("cannot reach local herdrd")?;
        let mut bytes = serde_json::to_vec(request)?;
        bytes.push(b'\n');
        socket.write_all(&bytes).await?;
        let mut line = String::new();
        BufReader::new(socket).read_line(&mut line).await?;
        let reply: Reply = serde_json::from_str(&line)?;
        if !reply.ok
            && let Some(message) = reply.result.as_str()
        {
            bail!("{message}");
        }
        Ok(reply)
    };
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(async {
            timeout(LIMIT, exchange)
                .await
                .context("local herdrd did not respond")?
        })
}

pub fn call(mut request: Request) -> Result<ExitCode> {
    if let Request::Templates(templates::Command::Put { content, .. }) = &mut request {
        std::io::stdin()
            .take(templates::LIMIT as u64 + 1)
            .read_to_string(content)?;
        anyhow::ensure!(content.len() <= templates::LIMIT, "template exceeds 64 KiB");
    }
    let Reply { ok, result } = query(&request)?;
    match request {
        Request::Templates(templates::Command::Get { .. }) => {
            print!("{}", result.as_str().unwrap())
        }
        Request::Templates(templates::Command::List) => {
            for name in result.as_array().unwrap() {
                println!("{}", name.as_str().unwrap());
            }
        }
        Request::Invite { .. } | Request::Revoke { .. } => println!("{}", result.as_str().unwrap()),
        Request::Members { json: false } => {
            for member in result.as_array().unwrap() {
                println!(
                    "{}\t{}\t{}",
                    member["name"].as_str().unwrap(),
                    member["id"].as_str().unwrap(),
                    member["state"].as_str().unwrap()
                );
            }
        }
        Request::Status { json: false } | Request::Doctor { json: false } => print_status(&result),
        Request::Ping { json: false, name } => println!(
            "{name}: {:.2} ms via {} ({})",
            result["rtt_ms"].as_f64().unwrap(),
            result["path"]["selected"].as_str().unwrap(),
            result["path"]["address"].as_str().unwrap()
        ),
        _ => println!("{result}"),
    }
    Ok(if ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

pub struct Operator {
    pub endpoint: Endpoint,
    pub health: Arc<Health>,
    pub directory: Option<Arc<Directory>>,
    pub peer: Option<Peer>,
}

impl Operator {
    fn status(&self) -> Value {
        let me = self.endpoint.id();
        let network = health::network(&self.endpoint);
        let (role, control) = match &self.directory {
            Some(directory) => {
                let active = directory.authority.active();
                (
                    if active { "leader" } else { "standby" },
                    json!({"active": active}),
                )
            }
            None => ("peer", self.health.control()),
        };
        let mut issues = self.health.registry_errors.lock().unwrap().clone();
        if let Some(error) = self.health.template_error.lock().unwrap().clone() {
            issues.push(error);
        }
        if self
            .directory
            .as_ref()
            .is_some_and(|d| d.authority.active() && d.authority.templates.borrow().is_none())
        {
            issues.push(
                "template catalog unavailable; check templates.json and restart the server".into(),
            );
        }
        if control["connected"] == false {
            issues.push(format!(
                "control disconnected: {}",
                control["error"].as_str().unwrap_or("waiting for roster")
            ));
        }
        if network["relay_connected"] != true {
            issues.push("home relay disconnected".into());
        }
        let mut peers = Vec::new();
        let mut name = None;
        if let Some(peer) = &self.peer
            && let Some(view) = peer.routes.borrow().as_ref()
        {
            for m in &view.members {
                if m.id == me {
                    name = Some(m.name.clone());
                    continue;
                }
                let outbound = self.health.link(m.id, true);
                let inbound = self.health.link(m.id, false);
                let can_dial = view.allows(me, m.id);
                if can_dial && outbound.is_none() {
                    issues.push(format!("no selected hc path reported for {}", m.name));
                }
                peers.push(json!({
                    "id": m.id, "name": m.name, "can_dial": can_dial, "can_accept": view.allows(m.id, me),
                    "outbound": outbound, "inbound": inbound, "addresses": m.hints.addresses, "relay": m.hints.relay,
                }));
            }
        }
        json!({"version": env!("CARGO_PKG_VERSION"), "id": me, "name": name, "role": role, "control": control,
               "network": network, "peers": peers, "healthy": issues.is_empty(), "issues": issues})
    }

    pub(crate) async fn dispatch(&self, request: Request) -> Result<Reply> {
        let server = || self.directory.as_ref().context("requires server role");
        let result = match request {
            Request::Service => unreachable!(),
            Request::Templates(command) => {
                let authority = server()?.authority.clone();
                tokio::task::spawn_blocking(move || authority.manage_templates(command)).await??
            }
            Request::Invite { name, expires } => {
                let auth = server()?.authority.clone();
                Value::String(
                    tokio::task::spawn_blocking(move || auth.invite(name, expires)).await??,
                )
            }
            Request::Revoke { target } => {
                let auth = server()?.authority.clone();
                let id = tokio::task::spawn_blocking(move || auth.revoke(&target)).await??;
                Value::String(format!("revoked {id}"))
            }
            Request::Members { .. } => Value::Array(server()?.members().await?),
            Request::Status { .. } => self.status(),
            Request::Doctor { .. } => {
                let result = self.status();
                return Ok(Reply {
                    ok: result["healthy"] == true,
                    result,
                });
            }
            Request::Ping { name, .. } => {
                self.peer
                    .as_ref()
                    .context("requires peer role")?
                    .ping(&name)
                    .await?
            }
        };
        Ok(Reply { ok: true, result })
    }
}

#[derive(Default)]
pub struct Live {
    pub operator: Option<Arc<Operator>>,
    pub service: Option<Value>,
}

impl Live {
    async fn dispatch(state: &Mutex<Self>, request: Request) -> Result<Reply> {
        let operator = {
            let live = state.lock().unwrap();
            if matches!(request, Request::Service) {
                let mut result = live
                    .service
                    .clone()
                    .context("local herdrd is a foreground process")?;
                result["pid"] = json!(std::process::id());
                if let Some(operator) = &live.operator {
                    let status = operator.status();
                    result["mesh"] =
                        json!({"healthy": status["healthy"], "issues": status["issues"]});
                }
                return Ok(Reply { ok: true, result });
            }
            live.operator
                .clone()
                .context("no active mesh; run herdrd daemon check")?
        };
        operator.dispatch(request).await
    }

    async fn handle(state: &Mutex<Self>, socket: ipc::Stream) -> Result<()> {
        let mut reader = FramedRead::new(
            socket,
            LinesCodec::new_with_max_length(templates::MAX_CATALOG),
        );
        let line = reader.next().await.context("empty operator request")??;
        let reply = Self::dispatch(state, serde_json::from_str(&line)?)
            .await
            .unwrap_or_else(|e| Reply {
                ok: false,
                result: Value::String(e.to_string()),
            });
        let mut bytes = serde_json::to_vec(&reply)?;
        bytes.push(b'\n');
        reader.get_mut().write_all(&bytes).await?;
        reader.get_mut().flush().await?;
        Ok(())
    }

    pub async fn serve(
        state: Arc<Mutex<Self>>,
        mut listener: ipc::Listener,
        stop: CancellationToken,
    ) -> Result<()> {
        let mut handlers = JoinSet::new();
        loop {
            tokio::select! {
                _ = stop.cancelled() => break,
                Some(done) = handlers.join_next() => done?,
                accepted = ipc::accept(&mut listener) => {
                    let socket = accepted?;
                    let server = state.clone();
                    handlers.spawn(async move {
                        let _ = timeout(LIMIT, Self::handle(&server, socket)).await;
                    });
                }
            }
        }
        handlers.shutdown().await;
        Ok(())
    }
}
