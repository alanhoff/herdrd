use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File},
    io::{ErrorKind, Read, Write},
    path::Path,
    sync::Arc,
    time::Duration,
};

use anyhow::{Context, Result, ensure};
use clap::Subcommand;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;

use crate::{config, health::Health};

pub const LIMIT: usize = 64 * 1024;
pub const MAX_CATALOG: usize = 1024 * 1024;
pub type Catalog = BTreeMap<String, String>;
pub type Feed = watch::Sender<Option<Arc<Catalog>>>;

#[derive(Subcommand, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "lowercase", deny_unknown_fields)]
pub enum Command {
    /// List the names in the server library.
    List,
    /// Print native hc Markdown.
    Get { name: String },
    /// Publish Markdown from stdin. Replaces same-name local copies.
    Put {
        name: String,
        #[arg(skip)]
        content: String,
    },
    /// Remove a managed template from every joined account.
    Remove { name: String },
}

fn check_name(name: &str) -> Result<()> {
    let stem = name.split('.').next().unwrap().to_ascii_uppercase();
    ensure!(
        (1..=64).contains(&name.len())
            && name.starts_with(|c: char| c.is_ascii_alphanumeric())
            && !name.ends_with('.')
            && name
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
            && !matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
            && !matches!(
                stem.as_bytes(),
                [b'C', b'O', b'M', b'0'..=b'9'] | [b'L', b'P', b'T', b'0'..=b'9']
            ),
        "use a portable template name of 1–64 letters, digits, dots, hyphens or underscores"
    );
    Ok(())
}

fn check_content(content: &str) -> Result<()> {
    ensure!(content.len() <= LIMIT, "template exceeds 64 KiB");
    let mut lines = content.lines();
    ensure!(lines.next() == Some("---"), "start frontmatter with ---");
    let mut command = "";
    for line in lines.filter(|l| !l.trim().is_empty()) {
        if line == "---" {
            ensure!(!command.is_empty(), "missing command");
            return Ok(());
        }
        let (key, value) = line
            .split_once(':')
            .context("expected key: value in frontmatter")?;
        match key.trim() {
            "command" => command = value.trim(),
            "paste_gap_ms" => {
                value
                    .trim()
                    .parse::<u64>()
                    .context("invalid paste_gap_ms")?;
            }
            _ => {}
        }
    }
    anyhow::bail!("close frontmatter with ---")
}

pub fn parse(bytes: &[u8]) -> Result<Catalog> {
    ensure!(bytes.len() <= MAX_CATALOG, "catalog exceeds 1 MiB");
    let catalog: Catalog = serde_json::from_slice(bytes)?;
    let mut names = BTreeSet::new();
    for (name, content) in &catalog {
        check_name(name)?;
        ensure!(
            names.insert(name.to_ascii_lowercase()),
            "duplicate template name"
        );
        check_content(content)?;
    }
    Ok(catalog)
}

pub fn load(dir: &Path) -> Result<Catalog> {
    match fs::read(dir.join("templates.json")) {
        Ok(bytes) => parse(&bytes),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(Catalog::new()),
        Err(e) => Err(e.into()),
    }
}

fn replace(path: &Path, bytes: &[u8]) -> Result<()> {
    let dir = path.parent().unwrap();
    let mut file = tempfile::NamedTempFile::new_in(dir)?;
    file.write_all(bytes)?;
    file.as_file().sync_all()?;
    file.persist(path)?;
    #[cfg(unix)]
    File::open(dir)?.sync_all()?;
    Ok(())
}

// Called with the directory writer lock held.
pub fn manage(dir: &Path, feed: &Feed, command: Command) -> Result<Value> {
    let mut catalog = feed
        .borrow()
        .clone()
        .context("template catalog unavailable")?;
    let result = match command {
        Command::List => return Ok(json!(catalog.keys().collect::<Vec<_>>())),
        Command::Get { name } => return Ok(json!(catalog.get(&name).context("unknown template")?)),
        Command::Put { name, content } => {
            check_name(&name)?;
            check_content(&content)?;
            ensure!(
                !catalog
                    .keys()
                    .any(|n| n != &name && n.eq_ignore_ascii_case(&name)),
                "template names must be unique ignoring case"
            );
            Arc::make_mut(&mut catalog).insert(name.clone(), content);
            json!({"saved": name})
        }
        Command::Remove { name } => {
            Arc::make_mut(&mut catalog)
                .remove(&name)
                .context("unknown template")?;
            json!({"removed": name})
        }
    };
    let bytes = serde_json::to_vec(&catalog)?;
    ensure!(bytes.len() <= MAX_CATALOG, "catalog exceeds 1 MiB");
    replace(&dir.join("templates.json"), &bytes)?;
    feed.send_replace(Some(catalog));
    Ok(result)
}

enum Change<'a> {
    Write(&'a [u8]),
    Remove,
    Keep,
}

fn diff<'a>(managed: bool, local: Option<&[u8]>, desired: Option<&'a String>) -> Change<'a> {
    match desired {
        Some(text) if Some(text.as_bytes()) != local => Change::Write(text.as_bytes()),
        None if managed => Change::Remove,
        _ => Change::Keep,
    }
}

fn reconcile(dir: &Path, catalog: &Catalog) -> Result<()> {
    let ledger = dir.join(".herdrd-managed.json");
    if catalog.is_empty() && !ledger.try_exists()? {
        return Ok(());
    }
    fs::create_dir_all(dir)?;
    ensure!(
        dir.symlink_metadata()?.is_dir(),
        "template directory must not be a link"
    );
    let previous: BTreeSet<String> = match fs::read(&ledger) {
        Ok(bytes) => serde_json::from_slice(&bytes).context("invalid managed template names")?,
        Err(e) if e.kind() == ErrorKind::NotFound => BTreeSet::new(),
        Err(e) => return Err(e.into()),
    };
    for name in &previous {
        check_name(name)?;
    }
    let desired: BTreeSet<_> = catalog.keys().cloned().collect();
    // A crash between any two file operations must not orphan a managed template.
    if !desired.is_subset(&previous) {
        replace(&ledger, &serde_json::to_vec(&(&previous | &desired))?)?;
    }
    let mut failure = Ok(());
    // Delete first: the server may have changed only the case of a name.
    for name in previous.difference(&desired).chain(&desired) {
        let path = dir.join(format!("{name}.md"));
        let apply = || -> Result<()> {
            let mut bytes = Vec::new();
            let local = match path.symlink_metadata() {
                Ok(m) if m.is_file() && catalog.contains_key(name) => {
                    File::open(&path)?
                        .take(LIMIT as u64 + 1)
                        .read_to_end(&mut bytes)?;
                    Some(bytes.as_slice())
                }
                Ok(_) => None,
                Err(e) if e.kind() == ErrorKind::NotFound && !catalog.contains_key(name) => {
                    return Ok(());
                }
                Err(e) if e.kind() == ErrorKind::NotFound => None,
                Err(e) => return Err(e.into()),
            };
            match diff(previous.contains(name), local, catalog.get(name)) {
                Change::Write(bytes) => replace(&path, bytes)?,
                Change::Remove => fs::remove_file(&path)?,
                Change::Keep => {}
            }
            Ok(())
        };
        if let Err(e) = apply() {
            failure = Err(e.context(format!("template {name}")));
        }
    }
    failure?;
    if !previous.is_subset(&desired) {
        replace(&ledger, &serde_json::to_vec(&desired)?)?;
    }
    Ok(())
}

pub async fn sync(
    mut feed: watch::Receiver<Option<Arc<Catalog>>>,
    health: Arc<Health>,
    stop: CancellationToken,
) -> Result<()> {
    let dir = config::path()?
        .parent()
        .unwrap()
        .with_file_name("herdr-core")
        .join("templates");
    loop {
        let current = feed.borrow_and_update().clone();
        if let Some(catalog) = current {
            let path = dir.clone();
            let result = tokio::task::spawn_blocking(move || reconcile(&path, &catalog)).await?;
            *health.template_error.lock().unwrap() =
                result.err().map(|e| format!("template sync: {e:#}"));
        }
        tokio::select! {
            _ = stop.cancelled() => return Ok(()),
            changed = feed.changed() => if changed.is_err() { return Ok(()) },
            _ = tokio::time::sleep(Duration::from_secs(15)) => {}
        }
    }
}

#[test]
#[cfg(unix)]
fn unused_template_link_needs_no_sync() -> Result<()> {
    let root = tempfile::tempdir()?;
    let dir = root.path().join("templates");
    std::os::unix::fs::symlink(root.path(), &dir)?;
    reconcile(&dir, &Catalog::new())?;
    let catalog = Catalog::from([("review".into(), "---\ncommand: agent\n---".into())]);
    assert!(reconcile(&dir, &catalog).is_err());
    Ok(())
}

#[test]
fn server_wins_but_unmanaged_templates_survive() -> Result<()> {
    let root = tempfile::tempdir()?;
    let dir = root.path();
    let path = dir.join("review.md");
    let text = "---\ncommand: agent\n---\nReview";
    fs::write(&path, "local")?;
    fs::write(dir.join("mine.md"), "mine")?;
    let catalog = Catalog::from([("review".into(), text.into())]);
    reconcile(dir, &catalog)?;
    assert_eq!(fs::read_to_string(&path)?, text);
    fs::write(&path, "local edit")?;
    reconcile(dir, &catalog)?;
    assert_eq!(fs::read_to_string(&path)?, text);
    reconcile(dir, &Catalog::new())?;
    assert!(!path.exists());
    assert_eq!(fs::read_to_string(dir.join("mine.md"))?, "mine");
    assert!(check_name("../mine").is_err());
    assert!(check_content("---\ncommand:\n---").is_err());
    Ok(())
}
