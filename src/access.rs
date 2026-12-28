use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File, TryLockError},
    io::{ErrorKind, Write},
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{SystemTime, UNIX_EPOCH},
};

use anyhow::{Context, Result, bail, ensure};
use data_encoding::HEXLOWER;
use iroh::{EndpointId, Signature};
use serde::{Deserialize, Serialize};
use tokio::sync::watch;

use crate::{
    config::{self, Enrollment, digest, valid_bearer},
    roster::{Policy, valid_name},
    templates,
};

#[derive(Clone, PartialEq, Serialize, Deserialize)]
struct Invitation {
    name: Option<String>,
    expires_ms: u64,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Device {
    pub name: String,
    digest: String,
    pub revoked: bool,
}

#[derive(Default, Clone, PartialEq, Serialize, Deserialize)]
pub struct Book {
    invitations: BTreeMap<String, Invitation>,
    pub devices: BTreeMap<EndpointId, Device>,
}

pub fn claim(token: &str, name: &str, credential_digest: &str) -> String {
    format!(
        "herdrd enrollment v1\n{}\n{name}\n{credential_digest}",
        digest(token)
    )
}

fn now_ms() -> Result<u64> {
    Ok(SystemTime::now()
        .duration_since(UNIX_EPOCH)?
        .as_millis()
        .try_into()?)
}

impl Book {
    pub fn revoked(&self) -> BTreeSet<EndpointId> {
        self.devices
            .iter()
            .filter_map(|(&id, d)| d.revoked.then_some(id))
            .collect()
    }

    pub fn authorized(&self, id: EndpointId, name: Option<&str>, secret: &str) -> bool {
        valid_bearer(secret)
            && self.devices.get(&id).is_some_and(|d| {
                !d.revoked && name.is_none_or(|n| d.name == n) && d.digest == digest(secret)
            })
    }

    pub fn by_token(&self, secret: &str) -> Option<&Device> {
        if !valid_bearer(secret) {
            return None;
        }
        let hash = digest(secret);
        self.devices.values().find(|d| d.digest == hash)
    }

    fn redeem(
        &mut self,
        token: &str,
        id: EndpointId,
        name: &str,
        credential: &str,
        time: u64,
        allow_unbound: bool,
    ) -> Result<()> {
        let invitation = self
            .invitations
            .remove(&digest(token))
            .context("invalid invitation")?;
        ensure!(
            time < invitation.expires_ms
                && invitation
                    .name
                    .as_deref()
                    .map_or(allow_unbound, |n| n == name),
            "invitation rejected"
        );
        ensure!(
            !self.devices.contains_key(&id),
            "identity already registered or revoked"
        );
        ensure!(
            !self
                .devices
                .values()
                .any(|d| (!d.revoked && d.name == name) || d.digest == credential),
            "name or credential already registered"
        );
        self.devices.insert(
            id,
            Device {
                name: name.to_owned(),
                digest: credential.to_owned(),
                revoked: false,
            },
        );
        Ok(())
    }
}

pub struct Authority {
    pub mode: Enrollment,
    pub policy: Option<Policy>,
    pub hub: Option<String>,
    pub templates: templates::Feed,
    directory: PathBuf,
    lock: File,
    active: AtomicBool,
    writer: Mutex<()>,
    book: watch::Sender<Arc<Book>>,
}

impl Authority {
    pub fn open(
        mode: Enrollment,
        policy: Option<Policy>,
        hub: Option<String>,
        cluster: Option<PathBuf>,
    ) -> Result<Self> {
        let directory = cluster
            .map(|root| root.join("herdrd"))
            .unwrap_or(config::state()?.join("directory"));
        config::private_dir(&directory)?;
        let lock = config::private_file()
            .read(true)
            .create(true)
            .truncate(false)
            .open(directory.join("leader.lock"))?;
        Ok(Self {
            mode,
            policy,
            hub,
            templates: watch::channel(None).0,
            directory,
            lock,
            active: AtomicBool::new(false),
            writer: Mutex::new(()),
            book: watch::channel(Arc::new(Book::default())).0,
        })
    }

    pub fn active(&self) -> bool {
        self.active.load(Ordering::Acquire)
    }

    pub fn activate(&self) {
        self.active.store(true, Ordering::Release);
    }

    pub fn book(&self) -> Arc<Book> {
        self.book.borrow().clone()
    }

    pub fn subscribe(&self) -> watch::Receiver<Arc<Book>> {
        self.book.subscribe()
    }

    // A managed control endpoint authenticates as its own ID, not as a shared-mode client.
    pub fn relay_token(&self, secret: &str, id: EndpointId) -> String {
        if self.mode == Enrollment::Shared {
            return secret.to_owned();
        }
        let key = blake3::derive_key("herdrd server relay v1", secret.as_bytes());
        blake3::keyed_hash(&key, id.as_bytes()).to_hex().to_string()
    }

    // Called only by the election loop. The file stays open for the lifetime of the authority.
    pub fn elect(&self) -> Result<bool> {
        let leader = match self.lock.try_lock() {
            Ok(()) => true,
            Err(TryLockError::WouldBlock) => false,
            Err(TryLockError::Error(e)) => return Err(e.into()),
        };
        if self.mode == Enrollment::Invite {
            let book = match fs::read(self.directory.join("devices.json")) {
                Ok(bytes) => serde_json::from_slice(&bytes).context("invalid device ledger")?,
                Err(e) if e.kind() == ErrorKind::NotFound => Book::default(),
                Err(e) => return Err(e.into()),
            };
            if *self.book() != book {
                self.book.send_replace(Arc::new(book));
            }
        }
        if leader {
            match templates::load(&self.directory) {
                Ok(catalog) => {
                    self.templates.send_replace(Some(Arc::new(catalog)));
                }
                Err(e) => log::error!("template catalog unavailable: {e}"),
            }
        }
        Ok(leader)
    }

    pub fn manage_templates(&self, command: templates::Command) -> Result<serde_json::Value> {
        ensure!(self.active(), "not the active server");
        let _writer = self.writer.lock().unwrap();
        templates::manage(&self.directory, &self.templates, command)
    }

    // Blocking pool only. Commit the replacement before publishing it to relay and discovery.
    fn commit<T>(&self, update: impl FnOnce(&mut Book, u64) -> Result<T>) -> Result<T> {
        ensure!(
            self.active() && self.mode == Enrollment::Invite,
            "requires active invitation-mode server"
        );
        let _writer = self.writer.lock().unwrap();
        let mut book = (*self.book()).clone();
        let time = now_ms()?;
        book.invitations.retain(|_, i| i.expires_ms > time);
        let result = update(&mut book, time)?;
        let temp = self.directory.join("devices.tmp");
        let mut file = config::private_file()
            .create(true)
            .truncate(true)
            .open(&temp)?;
        file.write_all(&serde_json::to_vec(&book)?)?;
        file.sync_all()?;
        drop(file);
        fs::rename(temp, self.directory.join("devices.json"))?;
        self.book.send_replace(Arc::new(book));
        #[cfg(unix)]
        File::open(&self.directory)?.sync_all()?;
        Ok(result)
    }

    pub fn invite(&self, name: Option<String>, seconds: u64) -> Result<String> {
        ensure!(
            name.is_some() || self.policy.is_none(),
            "use --name with access policies"
        );
        ensure!(
            name.as_deref().is_none_or(valid_name) && seconds > 0,
            "invalid name or expiry"
        );
        ensure!(
            name.is_none() || name != self.hub,
            "name reserved for server"
        );
        self.commit(|book, time| {
            if let Some(name) = &name {
                ensure!(
                    !book.devices.values().any(|d| !d.revoked && d.name == *name),
                    "name already enrolled"
                );
            }
            let expires_ms = seconds
                .checked_mul(1000)
                .and_then(|duration| time.checked_add(duration))
                .context("expiry too large")?;
            let token = HEXLOWER.encode(&rand::random::<[u8; 32]>());
            book.invitations
                .insert(digest(&token), Invitation { name, expires_ms });
            Ok(token)
        })
    }

    pub fn enroll(
        &self,
        token: &str,
        id: EndpointId,
        name: &str,
        credential: &str,
        signature: &str,
    ) -> Result<()> {
        ensure!(
            valid_name(name) && self.hub.as_deref() != Some(name),
            "invalid device name"
        );
        ensure!(
            HEXLOWER.decode(credential.as_bytes())?.len() == 32 && credential != digest(""),
            "invalid credential digest"
        );
        let bytes = HEXLOWER.decode(signature.as_bytes())?;
        let proof = Signature::try_from(bytes.as_slice())?;
        id.verify(claim(token, name, credential).as_bytes(), &proof)?;
        self.commit(|book, time| {
            book.redeem(token, id, name, credential, time, self.policy.is_none())
        })
    }

    pub fn revoke(&self, target: &str) -> Result<EndpointId> {
        self.commit(|book, _| {
            let Some((&id, device)) = book
                .devices
                .iter_mut()
                .find(|(id, d)| !d.revoked && (d.name == target || id.to_string() == target))
            else {
                bail!("no active grant for this name or ID")
            };
            device.revoked = true;
            book.invitations
                .retain(|_, i| i.name.as_deref() != Some(&device.name));
            Ok(id)
        })
    }
}

#[test]
fn policy_change_revalidates_persisted_invites() -> Result<()> {
    let root = tempfile::tempdir()?;
    let start = |policy| -> Result<Authority> {
        let server = Authority::open(Enrollment::Invite, policy, None, Some(root.path().into()))?;
        assert!(server.elect()?);
        server.activate();
        Ok(server)
    };
    let before = start(None)?;
    let unbound = before.invite(None, 600)?;
    let bound = before.invite(Some("alpha".into()), 600)?;
    drop(before);

    let policy = serde_json::from_str(r#"{"allow":[{"from":"alpha","to":"bravo"}]}"#)?;
    let after = start(Some(policy))?;
    let key = iroh::SecretKey::generate();
    let enroll = |token: &str, secret: &str| {
        let hash = digest(secret);
        let proof = key.sign(claim(token, "alpha", &hash).as_bytes());
        after.enroll(
            token,
            key.public(),
            "alpha",
            &hash,
            &HEXLOWER.encode(&proof.to_bytes()),
        )
    };
    assert!(enroll(&unbound, "device").is_err());
    assert!(enroll(&bound, "").is_err());
    enroll(&bound, "device")?;
    assert!(
        after
            .book()
            .authorized(key.public(), Some("alpha"), "device")
    );
    Ok(())
}

#[test]
fn empty_credentials_never_authorize() {
    let id = iroh::SecretKey::generate().public();
    let mut book = Book::default();
    book.devices.insert(
        id,
        Device {
            name: "alpha".into(),
            digest: digest(""),
            revoked: false,
        },
    );
    assert!(book.by_token("").is_none());
    assert!(!book.authorized(id, None, ""));
    assert!(!book.authorized(id, Some("alpha"), ""));
}
