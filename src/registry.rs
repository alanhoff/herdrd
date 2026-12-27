use std::{
    collections::BTreeMap,
    io::ErrorKind,
    path::{Path, PathBuf},
    process::Stdio,
    sync::Arc,
    time::Duration,
};

use anyhow::{Context, Result, bail, ensure};
use iroh::EndpointId;
use serde::Deserialize;
use tokio::{
    fs,
    io::AsyncReadExt,
    process::Command,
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

#[derive(Deserialize)]
struct Machine {
    name: String,
    via: bool,
    target: String,
    state: String,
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
) -> Result<()> {
    let path = dir.join("owned.json");
    let mut owned: Owned = match fs::read(&path).await {
        Ok(bytes) => serde_json::from_slice(&bytes).context("invalid registration ownership")?,
        Err(e) if e.kind() == ErrorKind::NotFound => Owned::new(),
        Err(e) => return Err(e.into()),
    };
    let mut retry = interval(Duration::from_secs(3));
    loop {
        tokio::select! {
            _ = stop.cancelled() => return Ok(()),
            _ = retry.tick() => (),
            change = routes.changed() => if change.is_err() { return Ok(()); },
        }
        let Some(view) = routes.borrow_and_update().clone() else {
            continue;
        };
        let listing = machine(&["ls", "--json"], &stop)
            .await
            .and_then(|out| Ok(serde_json::from_slice::<Listing>(&out)?));
        let actual = match listing {
            Ok(list) => list.machines,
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
            match action {
                Action::Forget(name) => {
                    owned.remove(&name);
                }
                Action::Collision(name) => {
                    errors.push(format!(
                        "registry collision: leaving user machine for {name} untouched"
                    ));
                    continue;
                }
                Action::Remove(name) => {
                    if let Err(e) = machine(&["rm", &name], &stop).await {
                        errors.push(format!("remove {name}: {e}"));
                        continue;
                    }
                    owned.remove(&name);
                    // Re-list before the next name-only removal or replacement.
                    save(&path, &owned).await?;
                    retry.reset_immediately();
                    break;
                }
                Action::Add(name, target) => {
                    if let Err(e) =
                        machine(&["add", "--name", &name, "--via", &target], &stop).await
                    {
                        errors.push(format!("register {name}: {e}"));
                        continue;
                    }
                    owned.insert(name, target);
                }
            }
            save(&path, &owned).await?;
        }
        for error in &errors {
            log::info!("{error}");
        }
        *health.registry_errors.lock().unwrap() = errors;
    }
}
