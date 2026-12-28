use std::{
    collections::BTreeMap,
    io::ErrorKind,
    path::{Path, PathBuf},
    process::Stdio,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail, ensure};
use iroh::EndpointId;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::{
    fs,
    io::AsyncReadExt,
    process::Command,
    sync::{OwnedRwLockReadGuard, OwnedRwLockWriteGuard, RwLock},
    time::{interval, timeout},
};
use tokio_util::sync::CancellationToken;

use crate::{discovery::Routes, health::Health, roster::Roster};

type Owned = BTreeMap<String, String>;

const VIA: &str = if cfg!(windows) {
    "herdrd.exe wrap "
} else {
    "herdrd wrap "
};

#[derive(Deserialize)]
struct Listing {
    machines: Vec<Machine>,
}

#[derive(Clone, Deserialize)]
struct Machine {
    name: String,
    #[serde(default)]
    id: String,
    #[serde(default)]
    host: String,
    #[serde(default)]
    version: String,
    why: Option<String>,
    keeps_running_after_logout: Option<bool>,
    via: bool,
    target: String,
    state: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Target {
    pub endpoint: EndpointId,
    pub core: String,
    pub generation: u32,
}

struct Line {
    target: Target,
    machine: Machine,
    seen: Instant,
    lost: CancellationToken,
}

#[derive(Default)]
struct Observation {
    lines: BTreeMap<String, Line>,
    guards: BTreeMap<String, Arc<RwLock<()>>>,
}

#[derive(Clone)]
pub struct Bindings {
    pub me: EndpointId,
    routes: Routes,
    observed: Arc<Mutex<Observation>>,
}

pub struct Pin {
    pub name: Option<String>,
    pub target: Target,
    bindings: Bindings,
    lost: CancellationToken,
    _guard: Option<OwnedRwLockReadGuard<()>>,
}

const FRESH: Duration = Duration::from_secs(7);

impl Bindings {
    pub fn new(me: EndpointId, routes: Routes) -> Self {
        Self {
            me,
            routes,
            observed: Default::default(),
        }
    }

    fn observe(&self, view: &Roster, owned: &Owned, actual: &[Machine]) {
        let mut state = self.observed.lock().unwrap();
        let mut old = std::mem::take(&mut state.lines);
        for machine in actual {
            let Some(id) = machine
                .target
                .strip_prefix(VIA)
                .and_then(|s| s.parse().ok())
            else {
                continue;
            };
            if !machine.via
                || machine.id.is_empty()
                || owned.get(&machine.name) != Some(&machine.target)
                || !view.allows(self.me, id)
                || !view
                    .members
                    .iter()
                    .any(|m| m.name == machine.name && m.id == id)
            {
                continue;
            }
            let same = old.get(&machine.name).is_some_and(|line| {
                line.seen.elapsed() < FRESH
                    && line.target.endpoint == id
                    && line.target.core == machine.id
                    && line.machine.state == machine.state
            });
            let mut line = if same {
                old.remove(&machine.name).unwrap()
            } else {
                Line {
                    target: Target {
                        endpoint: id,
                        core: machine.id.clone(),
                        generation: rand::random(),
                    },
                    machine: machine.clone(),
                    seen: Instant::now(),
                    lost: CancellationToken::new(),
                }
            };
            line.machine = machine.clone();
            line.seen = Instant::now();
            state.lines.insert(machine.name.clone(), line);
        }
        for line in old.values() {
            line.lost.cancel();
        }
        state.guards.retain(|_, guard| Arc::strong_count(guard) > 1);
    }

    // Never wait on a command while reconciling the rest of the roster.
    fn mutation(&self, name: &str) -> Option<OwnedRwLockWriteGuard<()>> {
        let mut state = self.observed.lock().unwrap();
        if let Some(line) = state.lines.remove(name) {
            line.lost.cancel();
        }
        state
            .guards
            .entry(name.to_owned())
            .or_default()
            .clone()
            .try_write_owned()
            .ok()
    }

    fn allowed(&self, name: &str, id: EndpointId) -> bool {
        self.routes.borrow().as_ref().is_some_and(|view| {
            view.allows(self.me, id) && view.members.iter().any(|m| m.id == id && name == m.name)
        })
    }

    pub fn peers(&self) -> Vec<Value> {
        self.observed
            .lock()
            .unwrap()
            .lines
            .iter()
            .filter_map(|(name, line)| {
                if !self.allowed(name, line.target.endpoint) || line.seen.elapsed() >= FRESH {
                    return None;
                }
                let m = &line.machine;
                Some(
                    json!({"target":line.target,"name":name,"version":m.version,"host":m.host,
                "persistent":m.keeps_running_after_logout,"state":m.state,"why":m.why}),
                )
            })
            .collect()
    }

    pub fn local_name(&self) -> Option<String> {
        self.routes
            .borrow()
            .as_ref()?
            .members
            .iter()
            .find(|m| m.id == self.me)
            .map(|m| m.name.clone())
    }

    pub fn current(&self, saved: &Target) -> Result<Target> {
        if saved.endpoint == self.me {
            return Ok(saved.clone());
        }
        self.observed
            .lock()
            .unwrap()
            .lines
            .values()
            .find(|line| line.target.endpoint == saved.endpoint && line.target.core == saved.core)
            .map(|line| line.target.clone())
            .context("Original machine or core unavailable")
    }

    pub fn pin(&self, target: &Target, connect: bool) -> Result<Pin> {
        ensure!(!target.core.is_empty(), "Unknown core");
        let mut pin = Pin {
            name: None,
            target: target.clone(),
            bindings: self.clone(),
            lost: CancellationToken::new(),
            _guard: None,
        };
        if target.endpoint == self.me {
            ensure!(
                !connect && target.generation == 0 && self.local_name().is_some(),
                "Hub unavailable"
            );
            return Ok(pin);
        }
        let mut state = self.observed.lock().unwrap();
        let (name, line) = state
            .lines
            .iter()
            .find(|(_, line)| &line.target == target)
            .context("Machine changed or disconnected")?;
        ensure!(
            self.allowed(name, target.endpoint) && line.seen.elapsed() < FRESH,
            "Machine unavailable"
        );
        ensure!(
            connect || line.machine.state == "connected",
            "Machine is {}",
            line.machine.state
        );
        let name = name.clone();
        pin.name = Some(name.clone());
        pin.lost = line.lost.clone();
        pin._guard = Some(
            state
                .guards
                .entry(name)
                .or_default()
                .clone()
                .try_read_owned()
                .context("Registration changing")?,
        );
        Ok(pin)
    }
}

impl Pin {
    pub fn listed(&self, listing: &Value) -> bool {
        self.name.as_ref().is_none_or(|name| {
            listing["machines"].as_array().is_some_and(|machines| {
                machines.iter().any(|m| {
                    m["name"] == *name
                        && m["id"] == self.target.core
                        && m["state"] == "connected"
                        && m["via"] == true
                        && m["target"] == format!("{VIA}{}", self.target.endpoint)
                })
            })
        })
    }

    pub fn valid(&self) -> bool {
        let Some(name) = &self.name else {
            return self.bindings.local_name().is_some();
        };
        !self.lost.is_cancelled()
            && self.bindings.allowed(name, self.target.endpoint)
            && self
                .bindings
                .observed
                .lock()
                .unwrap()
                .lines
                .get(name)
                .is_some_and(|l| l.target == self.target && l.seen.elapsed() < FRESH)
    }

    pub async fn invalidated(&self) {
        let mut routes = self.bindings.routes.clone();
        while self.valid() {
            tokio::select! {
                _ = self.lost.cancelled() => return,
                result = routes.changed() => if result.is_err() { return; },
                _ = tokio::time::sleep(Duration::from_secs(1)) => {}
            }
        }
    }
}

enum Action {
    Forget(String),
    Remove(String),
    Collision(String),
    Add(String, String),
}

fn diff(view: &Roster, me: EndpointId, owned: &Owned, actual: &[Machine]) -> Vec<Action> {
    let desired: BTreeMap<_, _> = view
        .members
        .iter()
        .filter(|m| view.allows(me, m.id))
        .map(|m| (m.name.as_str(), format!("{VIA}{}", m.id)))
        .collect();
    let mut actions = Vec::new();
    for (name, target) in owned {
        if !actual
            .iter()
            .any(|m| m.name == *name && m.via && m.target == *target)
        {
            actions.push(Action::Forget(name.clone()));
        } else if desired.get(name.as_str()).map_or_else(
            || {
                !view.rebuilding
                    || view.members.iter().any(|member| member.name == *name)
                    || target
                        .strip_prefix(VIA)
                        .and_then(|s| s.parse::<EndpointId>().ok())
                        .is_some_and(|id| view.revoked.contains(&id))
            },
            |t| t != target,
        ) {
            actions.push(Action::Remove(name.clone()));
        }
    }
    for (name, target) in desired {
        match actual.iter().find(|m| m.name == name) {
            Some(m) if m.via && (m.target == target || owned.get(name) == Some(&m.target)) => (),
            Some(_) => actions.push(Action::Collision(name.to_owned())),
            None if actual.iter().any(|m| m.via && m.target == target) => {
                actions.push(Action::Collision(name.to_owned()))
            }
            None => actions.push(Action::Add(name.to_owned(), target)),
        }
    }
    actions
}

async fn machine(args: &[&str], stop: &CancellationToken) -> Result<Vec<u8>> {
    let mut child = Command::new("hc")
        .arg("machine")
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .context("start hc machine")?;
    let mut stdout = child.stdout.take().unwrap();
    let mut bytes = Vec::new();
    let result = tokio::select! {
        _ = stop.cancelled() => None,
        result = timeout(Duration::from_secs(25), async {
            tokio::try_join!(child.wait(), stdout.read_to_end(&mut bytes))
        }) => result.ok(),
    };
    let Some(result) = result else {
        child.kill().await?;
        bail!("hc machine {} interrupted or timed out", args[0]);
    };
    let (status, _) = result?;
    ensure!(status.success(), "hc machine {}: {status}", args[0]);
    Ok(bytes)
}

async fn save(path: &Path, owned: &Owned) -> Result<()> {
    let temp = path.with_extension("tmp");
    fs::write(&temp, serde_json::to_vec(owned)?).await?;
    fs::rename(temp, path).await?;
    Ok(())
}

pub async fn sync(
    me: EndpointId,
    mut routes: Routes,
    dir: PathBuf,
    health: Arc<Health>,
    stop: CancellationToken,
    bindings: Option<Bindings>,
) -> Result<()> {
    let path = dir.join("owned.json");
    let mut owned: Owned = match fs::read(&path).await {
        Ok(bytes) => serde_json::from_slice(&bytes).context("invalid registration ownership")?,
        Err(e) if e.kind() == ErrorKind::NotFound => Owned::new(),
        Err(e) => return Err(e.into()),
    };
    let mut retry = interval(Duration::from_secs(3));
    let list = async |view: &Roster, owned: &Owned| {
        let actual = machine(&["ls", "--json"], &stop)
            .await
            .and_then(|out| Ok(serde_json::from_slice::<Listing>(&out)?.machines));
        if let Some(b) = &bindings {
            b.observe(view, owned, actual.as_deref().unwrap_or_default());
        }
        actual
    };
    loop {
        tokio::select! {
            _ = stop.cancelled() => return Ok(()),
            _ = retry.tick() => (),
            change = routes.changed() => if change.is_err() { return Ok(()); },
        }
        let Some(view) = routes.borrow_and_update().clone() else {
            continue;
        };
        let actual = match list(&view, &owned).await {
            Ok(actual) => actual,
            Err(e) => {
                log::info!("registry list: {e}");
                *health.registry_errors.lock().unwrap() = vec![format!("registry list: {e}")];
                continue;
            }
        };
        let mut errors: Vec<_> = actual
            .iter()
            .filter(|m| m.state != "connected" && m.via && owned.get(&m.name) == Some(&m.target))
            .map(|m| format!("hc machine {}: {}", m.name, m.state))
            .collect();
        for action in diff(&view, me, &owned, &actual) {
            if stop.is_cancelled() || routes.has_changed().unwrap_or(true) {
                break;
            }
            let _guard = match (&bindings, &action) {
                (Some(b), Action::Remove(name) | Action::Add(name, _) | Action::Forget(name)) => {
                    let Some(guard) = b.mutation(name) else {
                        continue;
                    };
                    Some(guard)
                }
                _ => None,
            };
            let (name, target) = match action {
                Action::Forget(name) => {
                    owned.remove(&name);
                    save(&path, &owned).await?;
                    continue;
                }
                Action::Collision(name) => {
                    errors.push(format!(
                        "registry collision: leaving user machine for {name} untouched"
                    ));
                    continue;
                }
                Action::Remove(name) => (name, None),
                Action::Add(name, target) => (name, Some(target)),
            };
            // A single add probe can outlast FRESH. Keep observing the other lines.
            let result = {
                let args: &[&str] = match &target {
                    Some(t) => &["add", "--name", &name, "--via", t],
                    None => &["rm", &name],
                };
                let mut change = std::pin::pin!(machine(args, &stop));
                loop {
                    tokio::select! {
                        result = &mut change => break result,
                        observed = async { retry.tick().await; list(&view, &owned).await }, if bindings.is_some() => {
                            if let Err(e) = observed {
                                errors.push(format!("registry list: {e}"));
                            }
                        }
                    }
                }
            };
            if let Err(e) = result {
                errors.push(format!("{name}: {e}"));
                continue;
            }
            if let Some(target) = target {
                owned.insert(name, target);
            } else {
                owned.remove(&name);
                // Re-list before the next name-only removal or replacement.
                save(&path, &owned).await?;
                retry.reset_immediately();
                break;
            }
            save(&path, &owned).await?;
        }
        for error in &errors {
            log::info!("{error}");
        }
        *health.registry_errors.lock().unwrap() = errors;
    }
}
