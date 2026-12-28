use std::{
    env, fs,
    io::ErrorKind,
    process::ExitCode,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail, ensure};
use clap::Subcommand;
use iroh::SecretKey;
use serde_json::{Value, json};
use tokio::{task::JoinSet, time::MissedTickBehavior};
use tokio_util::sync::CancellationToken;

use crate::{Cli, Daemon, admin, config};

#[cfg_attr(target_os = "linux", path = "daemon/linux.rs")]
#[cfg_attr(target_os = "macos", path = "daemon/macos.rs")]
#[cfg_attr(windows, path = "daemon/windows.rs")]
mod native;

#[cfg(any(windows, target_os = "macos"))]
pub(crate) use native::log;

#[derive(Subcommand)]
pub enum Command {
    /// Enable boot startup and start supervision. Does not create or edit config.yaml.
    Setup,
    /// Show boot, service, configuration and mesh health.
    Check {
        #[arg(long)]
        json: bool,
    },
    /// Stop and unregister this account's service. Keep all mesh and hc state.
    Remove,
    #[command(hide = true)]
    Run,
    #[cfg(windows)]
    #[command(hide = true)]
    Restart,
    #[cfg(windows)]
    #[command(hide = true)]
    Manage { request: String },
}

pub enum Exit {
    Stop,
    Restart,
}

#[derive(Default)]
struct Registration {
    installed: bool,
    boot: bool,
    pid: Option<u32>,
    issue: Option<String>,
}

#[cfg(unix)]
fn account() -> Result<String> {
    // Called on the CLI thread before the runtime starts.
    unsafe {
        let uid = libc::geteuid();
        ensure!(uid != 0, "run herdrd daemon as the hc user, not root");
        let entry = libc::getpwuid(uid)
            .as_ref()
            .context("cannot resolve the hc account")?;
        Ok(std::ffi::CStr::from_ptr(entry.pw_name).to_str()?.to_owned())
    }
}

#[cfg(windows)]
use crate::windows::account;

fn environment() -> Result<Vec<(String, String)>> {
    let exe = env::current_exe()?;
    let mut paths = vec![
        exe.parent()
            .context("missing executable directory")?
            .to_owned(),
    ];
    if let Some(path) = env::var_os("PATH") {
        paths.extend(env::split_paths(&path).filter(|p| p.is_absolute()));
    }
    let bin = crate::update::bin_dir()?;
    if !paths.contains(&bin) {
        paths.push(bin);
    }
    let path = env::join_paths(paths)?
        .into_string()
        .map_err(|_| anyhow::anyhow!("invalid PATH"))?;
    let mut vars = vec![("PATH".to_string(), path)];
    for key in ["HOME", "XDG_CONFIG_HOME", "XDG_STATE_HOME", "HC_SESSION"] {
        if let Ok(value) = env::var(key) {
            vars.push((key.to_string(), value));
        }
    }
    Ok(vars)
}

pub fn command(command: Command) -> Result<ExitCode> {
    match command {
        Command::Check { json } => return Ok(check(json)),
        Command::Setup => {
            account()?;
            crate::update::maintain(false)?;
            native::setup()?;
            let until = Instant::now() + Duration::from_secs(10);
            loop {
                let registration = native::inspect()?;
                ensure!(
                    registration.boot && registration.issue.is_none(),
                    "{}",
                    registration
                        .issue
                        .as_deref()
                        .unwrap_or("service is not enabled at boot")
                );
                let result = runtime(&registration);
                if result
                    .as_ref()
                    .is_ok_and(|info| info["config"] != "pending" && info["config"] != "waiting")
                    || Instant::now() >= until
                {
                    let info = result?;
                    println!(
                        "herdrd enabled at boot for {}. Configuration: {} ({})",
                        account()?,
                        info["config"].as_str().unwrap_or("waiting"),
                        info["config_path"].as_str().unwrap_or("unknown")
                    );
                    break;
                }
                std::thread::sleep(Duration::from_millis(200));
            }
        }
        Command::Remove => {
            native::remove()?;
            println!("herdrd service removed. Configuration and state preserved.");
        }
        #[cfg(unix)]
        Command::Run => {
            account()?;
            if let Err(error) = service(CancellationToken::new()) {
                log::info!("service: {error}");
                return Ok(ExitCode::FAILURE);
            }
        }
        #[cfg(windows)]
        Command::Run => native::dispatch()?,
        #[cfg(windows)]
        Command::Restart => native::restart()?,
        #[cfg(windows)]
        Command::Manage { request } => native::manage(&request)?,
    }
    Ok(ExitCode::SUCCESS)
}

fn service(stop: CancellationToken) -> Result<Exit> {
    let (key, _lock) = config::identity()?;
    crate::drive(None, key, stop)
}

fn prepare(bytes: &[u8], key: &SecretKey) -> Result<Daemon> {
    let mut cfg = config::parse(bytes)?;
    let selector = cfg
        .daemon
        .take()
        .context("missing daemon.mode: set server or connect")?;
    let cli = match selector.mode.as_deref() {
        Some("server") => Cli::Server {
            bind: None,
            name: selector.name,
        },
        Some("connect") => Cli::Connect {
            url: None,
            name: selector
                .name
                .context("daemon.name is required in connect mode")?,
            secret: None,
            invite: None,
            invite_file: None,
        },
        _ => bail!("daemon.mode must be server or connect"),
    };
    Daemon::prepare(cli, cfg, key)
}

fn read_error(error: &std::io::Error) -> &'static str {
    if error.kind() == ErrorKind::NotFound {
        "missing"
    } else {
        "unreadable"
    }
}

pub async fn supervise(
    key: SecretKey,
    live: Arc<Mutex<admin::Live>>,
    stop: CancellationToken,
) -> Result<Exit> {
    let path = config::path()?;
    let exe = env::current_exe()?;
    let installed = tokio::fs::metadata(&exe).await?.modified()?;
    let mut info =
        json!({"config_path": path, "config": "waiting", "version":env!("CARGO_PKG_VERSION")});
    let mut tick = tokio::time::interval(Duration::from_secs(1));
    tick.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut sample = None;
    let mut active = None;
    let mut mesh = JoinSet::new();
    let shutdown = stop.child_token();
    let mut delay = Duration::from_secs(1);
    let mut retry_at = Instant::now();

    let exit = loop {
        {
            let mut state = live.lock().unwrap();
            if state.service.as_ref() != Some(&info) {
                log::info!(
                    "config: {}{}{}",
                    info["config"].as_str().unwrap(),
                    info["config_error"]
                        .as_str()
                        .map(|s| format!(": {s}"))
                        .unwrap_or_default(),
                    info["startup_error"]
                        .as_str()
                        .map(|s| format!("; startup: {s}"))
                        .unwrap_or_default()
                );
                state.service = Some(info.clone());
            }
        }
        tokio::select! {
            biased;
            _ = stop.cancelled() => break Exit::Stop,
            Some(done) = mesh.join_next() => {
                let result: Result<()> = done?;
                active = None;
                info["mode"] = Value::Null;
                info["name"] = Value::Null;
                info["startup_error"] = json!(result.err().map_or_else(|| "mesh stopped".to_owned(), |e| e.to_string()));
                retry_at = Instant::now() + delay;
                delay = (delay * 2).min(Duration::from_secs(30));
                continue;
            }
            _ = tick.tick() => (),
        }
        if tokio::fs::metadata(&exe)
            .await
            .and_then(|m| m.modified())
            .is_ok_and(|time| time != installed)
        {
            log::info!("executable replaced; restarting service");
            break Exit::Restart;
        }
        let bytes = match tokio::fs::read(&path).await {
            Ok(bytes) => bytes,
            Err(e) => {
                sample = None;
                info["config"] = json!(read_error(&e));
                info["config_error"] = json!(format!("cannot read config.yaml: {e}"));
                continue;
            }
        };
        let hash = blake3::hash(&bytes);
        if active == Some(hash) {
            sample = active;
            info["config"] = json!("valid");
            info["config_error"] = Value::Null;
            continue;
        }
        if sample.replace(hash) != Some(hash) {
            info["config"] = json!("pending");
            info["config_error"] = Value::Null;
            info["startup_error"] = Value::Null;
            retry_at = Instant::now();
            delay = Duration::from_secs(1);
            continue;
        }
        if Instant::now() < retry_at {
            continue;
        }
        // Bad samples are retried even when only a referenced credential or key changes.
        let identity = key.clone();
        let daemon = match tokio::task::spawn_blocking(move || prepare(&bytes, &identity)).await? {
            Ok(daemon) => daemon,
            Err(error) => {
                info["config"] = json!("invalid");
                info["config_error"] = json!(error.to_string());
                continue;
            }
        };
        if active.is_some() {
            log::info!("valid configuration change; restarting service");
            break Exit::Restart;
        }
        info["config"] = json!("valid");
        info["config_error"] = Value::Null;
        info["startup_error"] = Value::Null;
        info["applied"] = json!(hash.to_hex().as_str());
        info["mode"] = json!(if daemon.server.is_some() {
            "server"
        } else {
            "connect"
        });
        info["name"] = json!(daemon.name);
        active = Some(hash);
        mesh.spawn(crate::run(
            daemon,
            key.clone(),
            live.clone(),
            shutdown.child_token(),
        ));
    };
    shutdown.cancel();
    while let Some(done) = mesh.join_next().await {
        if let Err(error) = done? {
            log::info!("stopping: {error}");
        }
    }
    Ok(exit)
}

fn runtime(registration: &Registration) -> Result<Value> {
    let pid = registration.pid.context("service is not running")?;
    let info = admin::query(&admin::Request::Service)?.result;
    ensure!(
        info["pid"] == pid,
        "operator endpoint does not belong to the registered service"
    );
    Ok(info)
}

fn offline_config(path: &std::path::Path) -> Value {
    match fs::read(path) {
        Err(e) => {
            json!({"config": read_error(&e), "config_error": format!("cannot read config.yaml: {e}")})
        }
        Ok(bytes) => match config::existing_key()
            .and_then(|key| prepare(&bytes, &key.unwrap_or_else(SecretKey::generate)))
        {
            Ok(_) => json!({"config": "valid"}),
            Err(error) => json!({"config": "invalid", "config_error": error.to_string()}),
        },
    }
}

fn check(as_json: bool) -> ExitCode {
    let mut issues = Vec::new();
    let account = account().unwrap_or_else(|e| {
        issues.push(e.to_string());
        "unknown".into()
    });
    let registration = native::inspect();
    let known = registration.is_ok();
    let manager = match registration {
        Ok(manager) => {
            if let Some(error) = &manager.issue {
                issues.push(error.clone());
            } else if !manager.installed {
                issues.push("service not installed; run herdrd daemon setup".into());
            } else if !manager.boot {
                issues.push("service not enabled at boot; run herdrd daemon setup".into());
            }
            manager
        }
        Err(error) => {
            issues.push(error.to_string());
            Registration::default()
        }
    };
    let live = if manager.installed {
        runtime(&manager)
            .map_err(|error| issues.push(error.to_string()))
            .ok()
    } else {
        None
    };
    let mut info = live.unwrap_or_else(|| match config::path() {
        Ok(path) => {
            let mut info = offline_config(&path);
            info["config_path"] = json!(path);
            info
        }
        Err(error) => {
            issues.push(error.to_string());
            json!({"config": "unknown"})
        }
    });
    // A check can arrive between a save and the supervisor's next sample.
    if info["config"] == "valid"
        && let Some(applied) = info["applied"].as_str()
        && let Some(path) = info["config_path"].as_str()
    {
        match fs::read(path) {
            Ok(bytes) if applied != blake3::hash(&bytes).to_hex().as_str() => {
                info["config"] = json!("pending")
            }
            Err(e) => {
                info["config"] = json!(read_error(&e));
                info["config_error"] = json!(format!("cannot read config.yaml: {e}"));
            }
            _ => (),
        }
    }
    for field in ["config_error", "startup_error"] {
        if let Some(message) = info[field].as_str() {
            issues.push(message.into());
        }
    }
    let healthy = info["mesh"]["healthy"] == true;
    if let Some(problems) = info["mesh"]["issues"].as_array() {
        issues.extend(problems.iter().filter_map(Value::as_str).map(str::to_owned));
    }
    let current = info["config"] == "valid";
    let previous = !current && !info["mesh"].is_null();
    if manager.pid.is_some() && issues.is_empty() && (!current || !healthy) {
        issues.push(
            if current {
                "mesh is starting"
            } else {
                "waiting for stable configuration"
            }
            .into(),
        );
    }
    let ready = manager.installed
        && manager.boot
        && manager.pid.is_some()
        && current
        && healthy
        && issues.is_empty();
    if as_json {
        let report = json!({
            "installed": known.then_some(manager.installed), "boot_enabled": known.then_some(manager.boot),
            "running": known.then_some(manager.pid.is_some()), "pid": manager.pid, "account": account,
            "version": info["version"],
            "config_path": info["config_path"], "config": info["config"], "config_error": info["config_error"],
            "startup_error": info["startup_error"], "mode": info["mode"], "name": info["name"],
            "mesh": info["mesh"], "using_previous": previous, "ready": ready, "issues": issues,
        });
        println!("{report}");
    } else {
        let state = if !known {
            "unknown"
        } else if manager.pid.is_some() {
            "running"
        } else if manager.installed {
            "stopped"
        } else {
            "not installed"
        };
        let boot = if !known {
            "boot status unknown"
        } else if manager.boot {
            "enabled at boot"
        } else {
            "not enabled at boot"
        };
        println!("service   {state}  ·  {boot}  ·  account {account}");
        println!(
            "config    {}  ·  {}",
            info["config"].as_str().unwrap_or("unknown"),
            info["config_path"].as_str().unwrap_or("unknown")
        );
        if let Some(mode) = info["mode"].as_str() {
            println!(
                "active    {mode} {}{}",
                info["name"].as_str().unwrap_or(""),
                if previous {
                    "  ·  using previous configuration"
                } else {
                    ""
                }
            );
        }
        let mesh = if healthy {
            "healthy"
        } else if !info["mesh"].is_null() {
            "unhealthy"
        } else if !info["mode"].is_null() {
            "starting"
        } else if !current && manager.pid.is_some() {
            "waiting for configuration"
        } else {
            "inactive"
        };
        println!("mesh      {mesh}");
        for issue in issues {
            println!("issue     {issue}");
        }
    }
    if ready {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
