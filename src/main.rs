mod access;
mod admin;
mod config;
mod daemon;
mod dashboard;
mod discovery;
mod health;
mod ipc;
mod registry;
mod relay;
mod roster;
mod templates;
mod tunnel;
mod update;
#[cfg(windows)]
mod windows;

use std::{
    net::SocketAddr,
    path::PathBuf,
    process::ExitCode,
    sync::{Arc, Mutex},
    time::Duration,
};

use anyhow::{Context, Result, bail, ensure};
use clap::Parser;
use iroh::{Endpoint, SecretKey};
use rustls::pki_types::CertificateDer;
use tokio::{net::TcpListener, sync::watch, task::JoinSet, time::timeout};
use tokio_util::sync::CancellationToken;

use access::Authority;
use config::Mesh;
use discovery::Directory;
use tunnel::Peer;

struct Diagnostics(fn(&str));

impl log::Log for Diagnostics {
    fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
        metadata.target().split("::").next() == Some(env!("CARGO_CRATE_NAME"))
    }

    fn log(&self, record: &log::Record<'_>) {
        if self.enabled(record.metadata()) {
            (self.0)(&record.args().to_string());
        }
    }

    fn flush(&self) {}
}

#[derive(Parser)]
#[command(version, about)]
enum Cli {
    /// Run the private relay and directory. Add --name to participate.
    Server {
        #[arg(long)]
        bind: Option<SocketAddr>,
        #[arg(long)]
        name: Option<String>,
    },
    /// Publish this machine and register the other members with hc.
    Connect {
        #[arg(long)]
        url: Option<String>,
        #[arg(long)]
        name: String,
        /// Shared bearer token. Prefer peer.secret_file in config.yaml.
        #[arg(long, conflicts_with_all = ["invite", "invite_file"])]
        secret: Option<String>,
        /// Redeem a one-time invitation. Prefer --invite-file.
        #[arg(long, conflicts_with = "invite_file")]
        invite: Option<String>,
        /// Read a one-time invitation from a private file on the first run.
        #[arg(long)]
        invite_file: Option<PathBuf>,
    },
    /// Manage this account's always-on service.
    #[command(subcommand)]
    Daemon(daemon::Command),
    /// Update this account's herdrd and hc to the latest stable releases.
    Update,
    #[command(flatten)]
    Operator(admin::Request),
    #[command(hide = true)]
    Wrap { id: String, request: String },
    #[command(hide = true)]
    LocalFile,
}

struct Hosting {
    bind: SocketAddr,
    tls: rustls::ServerConfig,
    settings: config::Server,
}

struct Daemon {
    mesh: Mesh,
    name: Option<String>,
    dashboard: Option<config::Dashboard>,
    mcp: Option<config::Mcp>,
    server: Option<Hosting>,
    invitation: Option<String>,
    ca: Vec<CertificateDer<'static>>,
}

impl Daemon {
    fn prepare(cli: Cli, mut cfg: config::Settings, key: &SecretKey) -> Result<Self> {
        let ca = cfg
            .ca_cert
            .as_deref()
            .map(config::certificates)
            .transpose()
            .context("invalid or unreadable ca_cert")?
            .unwrap_or_default();
        let mut roots = rustls::RootCertStore::empty();
        for cert in &ca {
            roots.add(cert.clone()).context("invalid CA certificate")?;
        }
        let daemon = match cli {
            Cli::Server { bind, name } => {
                let bind = bind.or(cfg.server.bind).context("missing server.bind")?;
                if let Some(rules) = &cfg.server.policy {
                    ensure!(
                        cfg.server.enrollment == config::Enrollment::Invite,
                        "an access policy requires server.enrollment: invite"
                    );
                    rules.validate()?;
                }
                let tls = cfg
                    .server
                    .tls()
                    .context("check server.tls_cert and server.tls_key")?;
                let mesh = Mesh {
                    origins: config::origins(cfg.server.public_url.take(), cfg.relays)
                        .context("server.public_url and relays must be HTTPS origins")?,
                    secret: config::credential(None, cfg.server.secret_file.as_deref())
                        .context("check server.secret_file")?,
                };
                ensure!(
                    cfg.mcp.as_ref().and_then(|m| m.auth)
                        != Some(blake3::hash(mesh.secret.as_bytes())),
                    "use a separate MCP token"
                );
                Self {
                    mesh,
                    name,
                    dashboard: cfg.dashboard,
                    mcp: cfg.mcp,
                    ca,
                    invitation: None,
                    server: Some(Hosting {
                        bind,
                        tls,
                        settings: cfg.server,
                    }),
                }
            }
            Cli::Connect {
                url,
                name,
                secret,
                invite,
                mut invite_file,
            } => {
                let origins = config::origins(url.or(cfg.peer.url), cfg.relays)
                    .context("peer.url and relays must be HTTPS origins")?;
                let mut mesh = Mesh::device(origins, key, &name);
                let enrolled = std::fs::read_to_string(config::state()?.join("enrolled"))
                    .is_ok_and(|marker| marker == mesh.marker());
                if secret.is_none() && invite.is_none() && invite_file.is_none() {
                    ensure!(
                        cfg.peer.secret_file.is_none() || cfg.peer.invite_file.is_none(),
                        "set only one of peer.invite_file and peer.secret_file"
                    );
                    invite_file = cfg.peer.invite_file;
                }
                let mut invitation = None;
                if !enrolled && (invite.is_some() || invite_file.is_some()) {
                    invitation = Some(
                        config::credential(invite, invite_file.as_deref())
                            .context("check peer.invite_file")?,
                    );
                } else if secret.is_some() || !enrolled {
                    mesh.secret = config::credential(secret, cfg.peer.secret_file.as_deref())
                        .context("check peer.secret_file or peer.invite_file")?;
                }
                Self {
                    mesh,
                    name: Some(name),
                    dashboard: None,
                    mcp: None,
                    ca,
                    server: None,
                    invitation,
                }
            }
            _ => unreachable!(),
        };
        if let Some(name) = &daemon.name {
            ensure!(roster::valid_name(name), "invalid hc machine name");
        }
        Ok(daemon)
    }
}

fn main() -> Result<ExitCode> {
    let _ = iroh_relay::tls::default_provider()
        .as_ref()
        .clone()
        .install_default();
    let cli = Cli::parse();
    let logger: &'static Diagnostics = match &cli {
        #[cfg(any(windows, target_os = "macos"))]
        Cli::Daemon(daemon::Command::Run) => &Diagnostics(daemon::log),
        _ => &Diagnostics(|message| eprintln!("{message}")),
    };
    log::set_logger(logger).expect("initialize diagnostics");
    log::set_max_level(log::LevelFilter::Info);
    if let Cli::LocalFile = cli {
        return dashboard::local_file();
    }
    if let Cli::Wrap { id, request } = cli {
        return Ok(match tunnel::wrap(&id, &request) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("herdrd wrap: {e}");
                // The pinned core treats 255 as transport failure, not a Windows probe.
                ExitCode::from(255)
            }
        });
    }
    if matches!(cli, Cli::Update) {
        println!("{}", update::maintain(true)?);
        return Ok(ExitCode::SUCCESS);
    }
    if matches!(cli, Cli::Operator(admin::Request::Doctor { .. })) {
        update::maintain(false)?;
    }
    if let Cli::Operator(command) = cli {
        return admin::call(command);
    }
    if let Cli::Daemon(command) = cli {
        return daemon::command(command);
    }
    let cfg = config::load()?;
    let (key, _lock) = config::identity()?;
    let daemon = Daemon::prepare(cli, cfg, &key)?;
    drive(Some(daemon), key, CancellationToken::new())?;
    Ok(ExitCode::SUCCESS)
}

async fn interrupt() -> Result<()> {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        let mut term = signal(SignalKind::terminate())?;
        tokio::select! {
            _ = term.recv() => (),
            result = tokio::signal::ctrl_c() => result?,
        }
    }
    #[cfg(windows)]
    tokio::signal::ctrl_c().await?;
    Ok(())
}

fn drive(
    foreground: Option<Daemon>,
    key: SecretKey,
    stop: CancellationToken,
) -> Result<daemon::Exit> {
    tokio::runtime::Runtime::new()?.block_on(async {
        let live = Arc::new(Mutex::new(admin::Live::default()));
        let listener =
            tokio::task::spawn_blocking(|| ipc::bind(&config::state()?, admin::SOCKET)).await??;
        let signals = cfg!(unix) || foreground.is_some();
        let mesh = async {
            if let Some(daemon) = foreground {
                run(daemon, key, live.clone(), stop.child_token()).await?;
                Ok(daemon::Exit::Stop)
            } else {
                daemon::supervise(key, live.clone(), stop.clone()).await
            }
        };
        tokio::pin!(mesh);
        let result = tokio::select! {
            result = &mut mesh => return result,
            result = admin::Live::serve(live.clone(), listener, stop.clone()) => result,
            result = interrupt(), if signals => result,
        };
        stop.cancel();
        mesh.await?;
        result?;
        Ok(daemon::Exit::Stop)
    })
}

async fn run(
    daemon: Daemon,
    key: SecretKey,
    live: Arc<Mutex<admin::Live>>,
    stop: CancellationToken,
) -> Result<()> {
    let Daemon {
        mesh,
        name,
        dashboard,
        mcp,
        server,
        invitation,
        ca,
    } = daemon;
    let socket = if name.is_some() {
        Some(
            tokio::task::spawn_blocking(|| -> Result<_> {
                let dir = config::session_dir()?;
                Ok((ipc::bind(&dir, tunnel::SOCKET)?, dir))
            })
            .await??,
        )
    } else {
        None
    };
    let mesh = Arc::new(mesh);
    let health = Arc::new(health::Health::default());
    let mut workers = JoinSet::new();
    let mut alpns = Vec::new();
    if server.is_some() {
        alpns.push(discovery::ALPN.to_vec());
    }
    if socket.is_some() {
        alpns.push(tunnel::ALPN.to_vec());
        alpns.push(tunnel::PING_ALPN.to_vec());
    }
    let host = if let Some(Hosting {
        bind,
        tls,
        settings,
    }) = server
    {
        let hub = name.clone();
        let authority = tokio::task::spawn_blocking(move || {
            Authority::open(
                settings.enrollment,
                settings.policy,
                hub,
                settings.cluster_dir,
            )
        })
        .await??;
        Some((bind, tls, Arc::new(authority)))
    } else {
        None
    };
    let authority = host.as_ref().map(|(_, _, authority)| authority.as_ref());
    let endpoint = relay::endpoint(key.clone(), &mesh, authority, ca, alpns).await?;
    log::info!("endpoint id={}", endpoint.id());
    if let Some(token) = invitation {
        tokio::select! {
            _ = stop.cancelled() => return Ok(()),
            result = timeout(
                Duration::from_secs(90),
                relay::enroll(&endpoint, &mesh, &key, name.as_deref().unwrap(), &token),
            ) => result.context("enrollment timeout")??,
        }
        tokio::fs::write(config::state()?.join("enrolled"), mesh.marker()).await?;
        endpoint.network_change().await;
    }
    let (publish, routes) = watch::channel(None);
    let bindings = (dashboard.is_some() || mcp.is_some())
        .then_some(())
        .and(socket.as_ref())
        .map(|_| registry::Bindings::new(endpoint.id(), routes.clone()));
    let web_tasks = tokio_util::task::TaskTracker::new();
    let directory = if let Some((bind, tls, authority)) = host {
        let mcp_bind = mcp.as_ref().and_then(|m| m.http_bind);
        let site = dashboard::Site::new(
            dashboard,
            mcp,
            mesh.primary().as_str(),
            authority.mode,
            relay::client(&endpoint)?,
            live.clone(),
            bindings.clone(),
            web_tasks.clone(),
            stop.clone(),
        )?;
        if let Some(addr) = mcp_bind {
            let listener = TcpListener::bind(addr).await.context("bind mcp.http_bind")?;
            log::info!("MCP: http://{}/mcp", listener.local_addr()?);
            workers.spawn(site.clone().serve_mcp(listener));
        }
        workers.spawn(relay::serve(
            bind,
            tls,
            move |req| Box::pin(site.clone().handle(req)),
            mesh.clone(),
            authority.clone(),
            endpoint.clone(),
            stop.clone(),
        ));
        tokio::select! {
            Some(result) = workers.join_next() => return result?,
            _ = stop.cancelled() => {
                while let Some(done) = workers.join_next().await { done??; }
                endpoint.close().await;
                return Ok(());
            }
            result = timeout(Duration::from_secs(30), endpoint.online()) =>
                result.context("unable to reach own relay; check public_url and CA")?,
        }
        Some(Arc::new(Directory::new(
            &endpoint,
            mesh.clone(),
            authority,
            publish.clone(),
        )))
    } else {
        None
    };
    let catalog = directory
        .as_ref()
        .map_or_else(|| watch::channel(None).0, |d| d.authority.templates.clone());
    let peer = if let Some((listener, dir)) = socket {
        workers.spawn(templates::sync(
            catalog.subscribe(),
            health.clone(),
            stop.clone(),
        ));
        let peer = Peer {
            endpoint: endpoint.clone(),
            routes: routes.clone(),
            stop: stop.clone(),
            trace_paths: std::env::var_os("HERDRD_PATHS").is_some(),
            health: health.clone(),
        };
        workers.spawn(peer.clone().listen(listener));
        workers.spawn(registry::sync(
            endpoint.id(),
            routes,
            dir,
            health.clone(),
            stop.clone(),
            bindings,
        ));
        Some(peer)
    } else {
        None
    };
    live.lock().unwrap().operator = Some(Arc::new(admin::Operator {
        endpoint: endpoint.clone(),
        health: health.clone(),
        directory: directory.clone(),
        peer: peer.clone(),
    }));
    workers.spawn(accept(
        endpoint.clone(),
        directory.clone(),
        peer,
        stop.clone(),
    ));
    if let Some(directory) = directory {
        workers.spawn(directory.maintain(endpoint.clone(), stop.clone()));
    } else {
        workers.spawn(discovery::follow(
            endpoint.clone(),
            mesh,
            name.unwrap(),
            publish,
            catalog,
            health,
            stop.clone(),
        ));
    }
    let result = tokio::select! {
        _ = stop.cancelled() => Ok(()),
        Some(result) = workers.join_next() => result.map_err(anyhow::Error::from).and_then(|r| r),
    };
    live.lock().unwrap().operator = None;
    stop.cancel();
    web_tasks.close();
    web_tasks.wait().await;
    while let Some(done) = workers.join_next().await {
        if let Err(e) = done? {
            log::info!("stopping: {e}");
        }
    }
    endpoint.close().await;
    result
}

async fn accept(
    endpoint: Endpoint,
    directory: Option<Arc<Directory>>,
    peer: Option<Peer>,
    stop: CancellationToken,
) -> Result<()> {
    let mut clients = JoinSet::new();
    loop {
        tokio::select! {
            _ = stop.cancelled() => break,
            Some(done) = clients.join_next() => done?,
            incoming = endpoint.accept() => {
                let incoming = incoming.context("endpoint closed")?;
                let (directory, peer, stop) = (directory.clone(), peer.clone(), stop.clone());
                clients.spawn(async move {
                    let result: Result<()> = async {
                        let conn = tokio::select! {
                            _ = stop.cancelled() => return Ok(()),
                            result = timeout(Duration::from_secs(10), incoming.into_future()) => result??,
                        };
                        match (conn.alpn(), directory, peer) {
                            (discovery::ALPN, Some(server), _) => tokio::select! {
                                _ = stop.cancelled() => Ok(()),
                                r = server.accept(conn) => r,
                            },
                            (tunnel::ALPN, _, Some(peer)) => peer.receive(conn).await,
                            (tunnel::PING_ALPN, _, Some(peer)) => tokio::select! {
                                _ = stop.cancelled() => Ok(()),
                                r = peer.echo(conn) => r,
                            },
                            _ => bail!("unexpected ALPN"),
                        }
                    }.await;
                    if let Err(e) = result {
                        log::info!("incoming: {e}");
                    }
                });
            }
        }
    }
    while let Some(done) = clients.join_next().await {
        done?;
    }
    Ok(())
}
