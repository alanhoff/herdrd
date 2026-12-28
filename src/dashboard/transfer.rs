//! The hub owns the checkpoint; the destination, not the socket, confirms progress.
use std::{
    collections::HashMap,
    io::Write,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use anyhow::{Context, Result, ensure};
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::{fs, time::timeout};
use tokio_util::sync::CancellationToken;
use tokio_websockets::Message;

use super::{
    Session,
    core::{Core, Fault, text},
    local::{CHUNK, hash},
    stream::{Socket, Workspace, receive, send, send_json, valid_id},
};
use crate::{
    config,
    registry::{Pin, Target},
};

pub(super) struct Jobs {
    dir: PathBuf,
    running: Mutex<HashMap<String, CancellationToken>>,
}

struct Run(Arc<Jobs>, String, CancellationToken);

impl Drop for Run {
    fn drop(&mut self) {
        self.0.running.lock().unwrap().remove(&self.1);
    }
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(deny_unknown_fields)]
struct Remote {
    target: Target,
    path: String,
}

#[derive(Serialize, Deserialize)]
struct Job {
    id: String,
    from: Option<Remote>,
    to: Option<Remote>,
    name: String,
    size: u64,
    chunk: usize,
    modified: u64,
    policy: String,
    source: Value,
    stage: Value,
    offset: u64,
    verified: u64,
    digests: Vec<String>,
    phase: String,
    expires: u64,
    error: Option<String>,
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

impl Jobs {
    pub fn new(dir: PathBuf) -> Self {
        Self {
            dir,
            running: Mutex::default(),
        }
    }

    fn claim(self: &Arc<Self>, id: &str) -> Result<Run> {
        let mut running = self.running.lock().unwrap();
        ensure!(valid_id(id), "Invalid transfer ID");
        ensure!(!running.contains_key(id), "Transfer already active");
        ensure!(running.len() < 4, "Four transfers are already active");
        let token = CancellationToken::new();
        running.insert(id.to_owned(), token.clone());
        Ok(Run(self.clone(), id.to_owned(), token))
    }

    async fn load(&self, id: &str) -> Result<Job> {
        ensure!(valid_id(id), "Invalid transfer ID");
        let data = fs::read(self.dir.join(format!("{id}.json")))
            .await
            .context("No transfer on this hub")?;
        let job: Job = serde_json::from_slice(&data)?;
        ensure!(
            job.id == id
                && job.chunk == CHUNK
                && job.verified <= job.offset
                && job.offset <= job.size
                && (job.offset == job.size || job.offset.is_multiple_of(CHUNK as u64))
                && job.digests.len() as u64 == job.offset.div_ceil(CHUNK as u64),
            "Invalid transfer record"
        );
        Ok(job)
    }

    async fn save(&self, job: &Job) -> Result<()> {
        let dir = self.dir.clone();
        let path = dir.join(format!("{}.json", job.id));
        let data = serde_json::to_vec(job)?;
        // A cancelled stream must not release its claim ahead of a pending rename.
        tokio::task::block_in_place(move || -> Result<()> {
            if !dir.exists() {
                config::private_dir(&dir)?;
            }
            let temp = path.with_extension("tmp");
            if temp.try_exists()? {
                std::fs::remove_file(&temp)?;
            }
            let mut f = config::private_file().create_new(true).open(&temp)?;
            f.write_all(&data)?;
            f.sync_all()?;
            drop(f);
            std::fs::rename(temp, path)?;
            #[cfg(unix)]
            std::fs::File::open(dir)?.sync_all()?;
            Ok(())
        })
    }
}

impl Job {
    fn summary(&self) -> Value {
        json!({"id":self.id,"from":self.from,"to":self.to,"name":self.name,"size":self.size,
            "modified":self.modified,"offset":self.offset,"verified":self.verified,"phase":self.phase,
            "policy":self.policy,"error":self.error,"expires":self.expires})
    }

    fn destination(&self, op: &str) -> Value {
        let to = self.to.as_ref().unwrap();
        let mut params = json!({"op":op,"path":to.path,"id":self.id,"claim":self.stage.as_str(),"identity":self.stage["identity"],
            "version":self.stage["version"],"policy":self.policy});
        if self
            .from
            .as_ref()
            .is_some_and(|r| r.target.endpoint == to.target.endpoint)
        {
            params["source"] = self.source["identity"].clone();
        }
        params
    }

    fn source_range(&self, op: &str, offset: u64, len: u64) -> Value {
        json!({"op":op,"path":self.source["path"],"version":self.source["version"],"offset":offset,"length":len})
    }

    async fn discard_archive(&mut self, core: &mut Core, pin: &Pin) -> Result<()> {
        core.metadata(
            pin,
            json!({"op":"archive.discard","path":self.from.as_ref().unwrap().path,
            "archive":self.source["archive"],"identity":self.source["identity"]}),
        )
        .await?;
        self.source = Value::Null;
        Ok(())
    }

    fn next(&self, offset: u64) -> u64 {
        (self.size - offset).min(CHUNK as u64)
    }

    fn range(&self, kind: &str, at: u64, digest: &str) -> Value {
        json!({"event":kind,"id":self.id,"offset":at,"length":self.next(at),"digest":digest})
    }

    async fn begin(hub: &Workspace, selected: &Target, id: &str, p: &Value) -> Result<Self> {
        let mut job = Job {
            id: id.into(),
            from: serde_json::from_value(p["from"].clone())?,
            to: serde_json::from_value(p["to"].clone())?,
            name: text(p, "name")?.to_owned(),
            size: p["size"].as_u64().unwrap_or_default(),
            modified: p["modified"].as_u64().unwrap_or_default(),
            policy: text(p, "policy")?.to_owned(),
            source: Value::Null,
            stage: Value::Null,
            chunk: CHUNK,
            offset: 0,
            verified: 0,
            digests: vec![],
            phase: "ready".into(),
            expires: now() + 7 * 86400,
            error: None,
        };
        ensure!(
            matches!(job.policy.as_str(), "cancel" | "both" | "replace"),
            "Invalid conflict choice"
        );
        ensure!(
            !job.name.contains(['/', '\\', '\0']) && !matches!(job.name.as_str(), "." | ".."),
            "Invalid file name"
        );
        ensure!(
            job.from
                .as_ref()
                .or(job.to.as_ref())
                .is_some_and(|r| &r.target == selected),
            "Select a source or destination"
        );
        ensure!(
            !fs::try_exists(hub.jobs.dir.join(format!("{id}.json"))).await?,
            "Transfer already exists. Resume it instead."
        );
        let mut core = Core::open().await?;
        if let Some(from) = &job.from {
            let pin = hub.pin(&from.target, false)?;
            if let Some(items) = p["archive"].as_array() {
                ensure!(
                    job.to.is_none() && !items.is_empty(),
                    "Select items for download"
                );
                let selection = serde_json::to_vec(items)?;
                ensure!(selection.len() <= CHUNK, "Select fewer items");
                let token = format!("{:032x}", rand::random::<u128>());
                job.phase = "preparing".into();
                job.source = json!({"archive":token});
                hub.jobs.save(&job).await?;
                let header = json!({"op":"archive","path":from.path,"archive":token});
                let data = match core.utility(&pin, header, &selection).await {
                    Ok(v) => v,
                    Err(e) => {
                        if !matches!(e.downcast_ref::<Fault>(), Some(Fault::Unknown(_))) {
                            fs::remove_file(hub.jobs.dir.join(format!("{id}.json"))).await?;
                        }
                        return Err(e);
                    }
                };
                job.source = serde_json::from_slice(&data)
                    .with_context(|| Fault::Unknown("Invalid ZIP response.".into()))?;
                job.source["archive"] = json!(token);
                job.phase = "ready".into();
            } else {
                job.source = core
                    .metadata(
                        &pin,
                        json!({"op":"stat","path":from.path,"stamp":p["stamp"]}),
                    )
                    .await?;
                job.from.as_mut().unwrap().path = text(&job.source, "path")?.into();
            }
            job.size = job.source["size"].as_u64().context("Missing source size")?;
        }
        ensure!(job.size < (1u64 << 53), "Unsupported file size");
        if let Some(to) = &job.to {
            ensure!(
                !job.from.as_ref().is_some_and(
                    |from| from.target.endpoint == to.target.endpoint && from.path == to.path
                ),
                "Source equals destination"
            );
            let pin = hub.pin(&to.target, false)?;
            job.stage = json!(format!("{:032x}", rand::random::<u128>()));
            hub.jobs.save(&job).await?;
            if let Err(e) = job.create(&mut core, &pin).await {
                if !matches!(e.downcast_ref::<Fault>(), Some(Fault::Unknown(_))) {
                    fs::remove_file(hub.jobs.dir.join(format!("{id}.json"))).await?;
                }
                return Err(e);
            }
        }
        hub.jobs.save(&job).await?;
        Ok(job)
    }

    async fn create(&mut self, core: &mut Core, pin: &Pin) -> Result<()> {
        let stage = core.metadata(pin, self.destination("create")).await?;
        self.to.as_mut().unwrap().path = text(&stage, "path")
            .with_context(|| Fault::Unknown("Missing staging destination.".into()))?
            .into();
        self.stage = stage;
        Ok(())
    }

    async fn write(
        &mut self,
        core: &mut Core,
        pin: &Pin,
        bytes: &[u8],
        digest: &str,
    ) -> Result<()> {
        ensure!(
            bytes.len() as u64 == self.next(self.offset) && hash(bytes) == digest,
            Fault::Conflict("Source digest mismatch".into())
        );
        let mut params = self.destination("write");
        params["offset"] = json!(self.offset);
        params["length"] = json!(bytes.len());
        params["digest"] = json!(digest);
        let answer = core.utility(pin, params, bytes).await?;
        self.stage["version"] = serde_json::from_slice::<Value>(&answer)?["version"].take();
        Ok(())
    }

    async fn verify(&self, core: &mut Core, from: Option<&Pin>, to: Option<&Pin>) -> Result<()> {
        let at = self.verified;
        let len = self.next(at);
        let digest = &self.digests[(at / CHUNK as u64) as usize];
        if let Some(pin) = from {
            let checked = core
                .metadata(pin, self.source_range("digest", at, len))
                .await?;
            ensure!(
                checked["digest"] == *digest,
                Fault::Conflict("Source data changed".into())
            );
        }
        if let Some(pin) = to {
            let mut params = self.destination("verify");
            params["offset"] = json!(at);
            params["length"] = json!(len);
            params["digest"] = json!(digest);
            let checked = core.metadata(pin, params).await?;
            ensure!(
                checked["version"] == self.stage["version"],
                Fault::Conflict("Staging file changed".into())
            );
        }
        Ok(())
    }

    async fn publish(&mut self, hub: &Workspace, core: &mut Core, pin: &Pin) -> Result<()> {
        ensure!(
            self.verified == self.size && self.offset == self.size,
            "Incomplete transfer"
        );
        self.phase = "publishing".into();
        hub.jobs.save(self).await?;
        let mut params = self.destination("publish");
        params["size"] = json!(self.size);
        params["mode"] = self.source["mode"].clone();
        let published = core.metadata(pin, params).await?;
        if let Some(error) = published["error"].as_str() {
            self.phase = if published["conflict"] == true {
                "conflict"
            } else {
                "failed"
            }
            .into();
            anyhow::bail!("{error}");
        }
        ensure!(
            published["identity"] == self.stage["identity"] && published["size"] == self.size,
            Fault::Conflict("Published file changed".into())
        );
        self.phase = "complete".into();
        hub.jobs.save(self).await
    }
}

impl Job {
    fn remote(&self) -> &Remote {
        self.from.as_ref().or(self.to.as_ref()).unwrap()
    }

    fn pins(&mut self, hub: &Workspace) -> Result<(Option<Pin>, Option<Pin>)> {
        let pin = |r: &mut Remote| {
            r.target = hub.bindings.current(&r.target)?;
            hub.pin(&r.target, false)
        };
        Ok((
            self.from.as_mut().map(pin).transpose()?,
            self.to.as_mut().map(pin).transpose()?,
        ))
    }

    fn paused(&mut self) {
        if !matches!(
            self.phase.as_str(),
            "complete" | "staged" | "publishing" | "conflict" | "failed" | "preparing"
        ) {
            self.phase = "paused".into();
        }
    }

    async fn source_check(&self, core: &mut Core, from: Option<&Pin>) -> Result<()> {
        if let Some(pin) = from {
            let facts = core.metadata(pin, self.source_range("stat", 0, 0)).await?;
            ensure!(
                facts["version"] == self.source["version"],
                Fault::Conflict("Source changed. Start a new transfer.".into())
            );
        }
        Ok(())
    }

    // If the publish reply was lost, the final name must still refer to our very
    // same file. Verify its bytes, never replay an unconditional replacement.
    async fn published(&mut self, hub: &Workspace, core: &mut Core, pin: &Pin) -> Result<bool> {
        if self.phase != "publishing" {
            return Ok(false);
        }
        let facts = core.metadata(pin, self.destination("published")).await?;
        if facts.is_null() {
            return Ok(false);
        }
        let mut at = 0;
        for digest in &self.digests {
            let range = core
                .metadata(
                    pin,
                    json!({"op":"digest","path":facts["path"],"version":facts["version"],
                "offset":at,"length":self.next(at)}),
                )
                .await?;
            ensure!(
                range["digest"] == *digest,
                Fault::Conflict("Published data changed".into())
            );
            at += self.next(at);
        }
        self.phase = "complete".into();
        self.error = None;
        hub.jobs.save(self).await?;
        Ok(true)
    }

    async fn restore(&mut self, hub: &Workspace, core: &mut Core, to: &Pin) -> Result<bool> {
        if self.published(hub, core, to).await? {
            return Ok(true);
        }
        if self.stage.is_string() {
            self.create(core, to).await?;
            hub.jobs.save(self).await?;
        }
        if self.offset == 0 {
            // The identity is durable. Drop the claim or an unacknowledged first range.
            let mut header = self.destination("truncate");
            header["offset"] = json!(0);
            self.stage["version"] = core.metadata(to, header).await?["version"].take();
            return Ok(false);
        }
        let stage = core.metadata(to, self.destination("check")).await?;
        let len = stage["size"].as_u64().context("Missing staged data")?;
        ensure!(
            len >= self.offset && len <= self.offset + self.next(self.offset),
            Fault::Conflict("Staged length changed".into())
        );
        if len == self.offset {
            ensure!(
                stage["version"] == self.stage["version"],
                Fault::Conflict("Staging file changed. Start a new transfer.".into())
            );
        } else {
            let mut header = self.destination("truncate");
            header["offset"] = json!(self.offset);
            self.stage["version"] = core.metadata(to, header).await?["version"].take();
            self.verified = 0;
            for (n, digest) in self.digests.iter().enumerate() {
                let at = n as u64 * CHUNK as u64;
                let mut check = self.destination("verify");
                check["offset"] = json!(at);
                check["length"] = json!(self.next(at));
                check["digest"] = json!(digest);
                core.metadata(to, check).await?;
            }
            hub.jobs.save(self).await?;
        }
        Ok(false)
    }

    fn prior(&self, header: &Value) -> Result<bool> {
        let at = header["offset"].as_u64().context("Missing range offset")?;
        ensure!(
            header["id"] == self.id
                && at <= self.offset
                && at.is_multiple_of(CHUNK as u64)
                && header["length"] == self.next(at),
            "Unexpected transfer range"
        );
        if at == self.offset {
            return Ok(false);
        }
        ensure!(
            header["digest"] == self.digests[(at / CHUNK as u64) as usize],
            Fault::Conflict("Conflicting range digest".into())
        );
        Ok(true)
    }

    async fn upload(&mut self, ws: &mut Socket, core: &mut Core, pin: &Pin) -> Result<String> {
        send_json(ws, self.range("upload", self.offset, "")).await?;
        loop {
            let header = timeout(Duration::from_secs(60), receive(ws)).await??;
            ensure!(header["event"] == "upload", "Expected upload data");
            let data = timeout(Duration::from_secs(60), ws.next())
                .await?
                .context(Fault::Paused("Upload interrupted"))??;
            let digest = text(&header, "digest")?;
            ensure!(
                data.is_binary() && header["length"] == data.as_payload().len(),
                "Incorrect transfer size"
            );
            if self.prior(&header)? {
                ensure!(
                    hash(data.as_payload()) == digest,
                    Fault::Conflict("Conflicting range bytes".into())
                );
                send_json(
                    ws,
                    json!({"event":"progress","id":self.id,"offset":self.offset}),
                )
                .await?;
                continue;
            }
            self.write(core, pin, data.as_payload(), digest).await?;
            return Ok(digest.to_owned());
        }
    }

    async fn process(
        &mut self,
        hub: &Workspace,
        mut ws: Option<&mut Socket>,
        from: Option<&Pin>,
        to: Option<&Pin>,
    ) -> Result<()> {
        let mut core = Core::open().await?;
        if let Some(pin) = to
            && self.restore(hub, &mut core, pin).await?
        {
            return Ok(());
        }
        self.source_check(&mut core, from).await?;
        if let Some(socket) = ws.as_deref_mut() {
            send_json(socket, json!({"event":"ready","job":self.summary()})).await?;
            // Re-prove the committed prefix of the reselected file or OPFS handle.
            for (n, digest) in self.digests.iter().enumerate() {
                let at = n as u64 * CHUNK as u64;
                send_json(socket, self.range("resume", at, digest)).await?;
                confirm(socket, self, "resume", at, digest).await?;
            }
        }
        self.phase = "running".into();
        self.error = None;
        while self.offset < self.size {
            let at = self.offset;
            let length = self.next(at);
            let digest = if let Some(source) = from {
                let data = core
                    .utility(source, self.source_range("read", at, length), &[])
                    .await?;
                ensure!(data.len() as u64 == length, "Incomplete source range");
                let digest = hash(&data);
                if let Some(dest) = to {
                    self.write(&mut core, dest, &data, &digest).await?;
                } else {
                    let socket = ws.as_deref_mut().context("Browser missing")?;
                    send_json(socket, self.range("download", at, &digest)).await?;
                    send(socket, Message::binary(data)).await?;
                    confirm(socket, self, "download", at, &digest).await?;
                }
                digest
            } else {
                self.upload(
                    ws.as_deref_mut().context("Browser missing")?,
                    &mut core,
                    to.unwrap(),
                )
                .await?
            };
            self.digests.push(digest);
            self.offset += length;
            self.expires = now() + 7 * 86400;
            hub.jobs.save(self).await?;
            if let Some(socket) = ws.as_deref_mut() {
                send_json(
                    socket,
                    json!({"event":"progress","id":self.id,"offset":self.offset}),
                )
                .await?;
            }
        }
        self.phase = "verifying".into();
        while self.verified < self.size {
            let at = self.verified;
            self.verify(&mut core, from, to).await?;
            if let Some(socket) = ws.as_deref_mut() {
                let digest = &self.digests[(at / CHUNK as u64) as usize];
                send_json(socket, self.range("verify", at, digest)).await?;
                confirm(socket, self, "verify", at, digest).await?;
            }
            self.verified += self.next(at);
            self.expires = now() + 7 * 86400;
            hub.jobs.save(self).await?;
        }
        self.source_check(&mut core, from).await?;
        if let Some(pin) = to {
            self.publish(hub, &mut core, pin).await?;
        } else {
            self.phase = "staged".into();
            hub.jobs.save(self).await?;
            if self.source["archive"].is_string() {
                if self
                    .discard_archive(&mut core, from.unwrap())
                    .await
                    .is_err()
                {
                    self.error = Some("ZIP cleanup deferred until dismissal or expiry.".into());
                }
                hub.jobs.save(self).await?;
            }
        }
        Ok(())
    }

    async fn run(
        &mut self,
        hub: &Workspace,
        session: &Session,
        run: &Run,
        ws: Option<&mut Socket>,
    ) -> Result<()> {
        let (from, to) = self.pins(hub)?;
        if self.phase != "publishing" {
            self.phase = "checking".into();
        }
        async fn invalid(pin: Option<&Pin>) {
            if let Some(p) = pin {
                p.invalidated().await
            } else {
                std::future::pending().await
            }
        }
        let result = tokio::select! {
            biased;
            _ = hub.stop.cancelled() => Err(Fault::Paused("Hub stopped").into()),
            _ = session.ended() => Err(Fault::Paused("Access expired").into()),
            _ = run.2.cancelled() => Err(Fault::Paused("Transfer paused").into()),
            _ = invalid(from.as_ref()) => Err(Fault::Paused("Source disconnected").into()),
            _ = invalid(to.as_ref()) => Err(Fault::Paused("Destination disconnected").into()),
            v=self.process(hub,ws,from.as_ref(),to.as_ref())=>v,
        };
        if let Err(e) = &result {
            if !matches!(
                self.phase.as_str(),
                "publishing" | "staged" | "failed" | "conflict"
            ) {
                self.phase = match e.downcast_ref::<Fault>() {
                    Some(Fault::Conflict(_)) => "conflict",
                    Some(Fault::Paused(_) | Fault::Unknown(_)) => "paused",
                    None if e.is::<tokio_websockets::Error>()
                        || e.is::<tokio::time::error::Elapsed>() =>
                    {
                        "paused"
                    }
                    None => "failed",
                }
                .into();
            }
            self.error = Some(e.to_string());
            hub.jobs.save(self).await?;
        }
        result
    }
}

async fn confirm(ws: &mut Socket, job: &Job, event: &str, at: u64, digest: &str) -> Result<()> {
    loop {
        let done = timeout(Duration::from_secs(60), receive(ws)).await??;
        if done["event"] == event
            && done["id"] == job.id
            && done["offset"] == at
            && done["length"] == job.next(at)
            && done["digest"] == digest
        {
            return Ok(());
        }
        ensure!(
            job.prior(&done)?,
            Fault::Conflict("Browser range mismatch".into())
        );
        if done["event"] == "upload" {
            let data = timeout(Duration::from_secs(60), ws.next())
                .await?
                .context(Fault::Paused("Upload interrupted"))??;
            ensure!(
                data.is_binary()
                    && done["length"] == data.as_payload().len()
                    && done["digest"] == hash(data.as_payload()),
                Fault::Conflict("Conflicting range bytes".into())
            );
        }
        send_json(
            ws,
            json!({"event":"progress","id":job.id,"offset":job.offset}),
        )
        .await?;
    }
}

async fn remove(hub: &Workspace, job: &mut Job) -> Result<()> {
    if job.source["archive"].is_string() {
        let (from, _) = job.pins(hub)?;
        job.discard_archive(&mut Core::open().await?, from.as_ref().unwrap())
            .await?;
    }
    if !matches!(job.phase.as_str(), "complete" | "staged") && job.to.is_some() {
        let (_, to) = job.pins(hub)?;
        let pin = to.as_ref().unwrap();
        let mut core = Core::open().await?;
        core.metadata(pin, job.destination("discard")).await?;
    }
    fs::remove_file(hub.jobs.dir.join(format!("{}.json", job.id))).await?;
    Ok(())
}

async fn listing(hub: &Arc<Workspace>) -> Result<Value> {
    let mut list = vec![];
    if !fs::try_exists(&hub.jobs.dir).await? {
        return Ok(json!([]));
    }
    let mut dir = fs::read_dir(&hub.jobs.dir).await?;
    while let Some(file) = dir.next_entry().await? {
        let name = file.file_name();
        let Some(id) = name
            .to_str()
            .and_then(|s| s.strip_suffix(".json"))
            .filter(|s| valid_id(s))
        else {
            continue;
        };
        let mut job = match hub.jobs.load(id).await {
            Ok(job) => job,
            Err(_) => {
                if matches!(fs::try_exists(file.path()).await, Ok(false)) {
                    continue;
                }
                list.push(
                    json!({"id":id,"name":"Transfer unavailable","phase":"blocked",
                    "error":"This transfer record could not be read."}),
                );
                continue;
            }
        };
        let running = hub.jobs.running.lock().unwrap().contains_key(id);
        if !running {
            job.paused();
            if job.phase == "preparing" {
                job.error =
                    Some("ZIP preparation interrupted. Cancel and select the items again.".into());
            }
        }
        let expired = job.expires <= now();
        if expired
            && let Ok(_claim) = hub.jobs.claim(id)
            && remove(hub, &mut job).await.is_ok()
        {
            continue;
        }
        let mut item = if !expired && job.pins(hub).is_ok() {
            job.summary()
        } else {
            json!({"id":id,"name":"Transfer unavailable","phase":"blocked","expires":job.expires,
                "error":if expired {"Expired. Could not clean up without access."} else {"Access to the original machine and core is required."}})
        };
        item["active"] = json!(running);
        list.push(item);
    }
    list.sort_by_key(|j| std::cmp::Reverse(j["expires"].as_u64()));
    Ok(json!(list))
}

pub(super) async fn action(
    hub: &Arc<Workspace>,
    session: &Session,
    action: &str,
    target: Option<&Target>,
    p: &Value,
    id: &str,
) -> Result<Value> {
    if action == "transfer.list" {
        return listing(hub).await;
    }
    let selected = target.context("Choose a machine")?;
    let start = action == "transfer.begin";
    let key = if start { id } else { text(p, "id")? };
    ensure!(valid_id(key), "Invalid transfer ID");
    if matches!(action, "transfer.pause" | "transfer.cancel") {
        let token = hub.jobs.running.lock().unwrap().get(key).cloned();
        if let Some(token) = token {
            let job = hub.jobs.load(key).await?;
            ensure!(
                job.remote().target.endpoint == selected.endpoint
                    && job.remote().target.core == selected.core,
                "Wrong transfer target"
            );
            token.cancel();
            timeout(Duration::from_secs(5), async {
                while hub.jobs.running.lock().unwrap().contains_key(key) {
                    tokio::time::sleep(Duration::from_millis(30)).await;
                }
            })
            .await
            .context("Waiting for transfer to pause")?;
        }
    }
    let run = hub.jobs.claim(key)?;
    let mut job = if start {
        Job::begin(hub, selected, id, p).await?
    } else {
        hub.jobs.load(key).await?
    };
    ensure!(
        job.remote().target.endpoint == selected.endpoint
            && job.remote().target.core == selected.core,
        "Wrong transfer target"
    );
    job.pins(hub)?;
    if action == "transfer.cancel" {
        remove(hub, &mut job).await?;
        return Ok(json!({"id":key,"phase":"cancelled"}));
    }
    if action == "transfer.pause" {
        job.paused();
        hub.jobs.save(&job).await?;
        return Ok(job.summary());
    }
    ensure!(
        start || action == "transfer.resume",
        "Unknown transfer action"
    );
    ensure!(
        job.expires > now() && !matches!(job.phase.as_str(), "staged" | "complete" | "preparing"),
        "Transfer already ended"
    );
    if job.to.is_some() && job.from.is_some() {
        let mut summary = job.summary();
        summary["active"] = json!(true);
        let worker = hub.clone();
        let session = session.clone();
        hub.tasks.spawn(async move {
            let _ = job.run(&worker, &session, &run, None).await;
        });
        Ok(summary)
    } else {
        Ok(job.summary())
    }
}

pub(super) async fn stream(
    hub: &Workspace,
    session: &Session,
    ws: &mut Socket,
    start: Value,
) -> Result<()> {
    let id = text(&start, "id")?;
    let run = hub.jobs.claim(id)?;
    let mut job = hub.jobs.load(id).await?;
    ensure!(
        job.from.is_some() != job.to.is_some()
            && !matches!(job.phase.as_str(), "staged" | "complete" | "preparing"),
        "Not a pending browser transfer"
    );
    ensure!(
        job.expires > now() && start["offset"] == job.offset && start["size"] == job.size,
        "Transfer changed. Refresh the queue."
    );
    if job.from.is_none() {
        ensure!(
            start["modified"] == job.modified,
            "Choose the original file"
        );
    }
    job.run(hub, session, &run, Some(ws)).await?;
    send_json(ws, json!({"event":"done","job":job.summary()})).await
}
