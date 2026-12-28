//! Local, generation-1 hc client. Only this module chooses RPC methods and target prefixes.
use std::{process::Stdio, time::Duration};

use anyhow::{Context, Result, bail, ensure};
use data_encoding::BASE64;
use futures_util::StreamExt;
use serde_json::{Value, json};
use tokio::{
    io::AsyncWriteExt,
    process::{Child, ChildStdin, ChildStdout, Command},
    time::timeout,
};
use tokio_util::codec::{FramedRead, LinesCodec};

use crate::registry::{Pin, Target};
use crate::roster::terminal_id;

#[derive(Debug)]
pub(super) enum Fault {
    Unknown(String),
    Paused(&'static str),
    Conflict(String),
}

impl std::fmt::Display for Fault {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unknown(reason) => write!(f, "Outcome unknown. {reason}"),
            Self::Paused(reason) => f.write_str(reason),
            Self::Conflict(reason) => f.write_str(reason),
        }
    }
}

impl std::error::Error for Fault {}

pub(super) struct Core {
    _child: Child,
    input: ChildStdin,
    output: FramedRead<ChildStdout, LinesCodec>,
    pub hello: Value,
}

impl Core {
    pub async fn open() -> Result<Self> {
        let mut child = Command::new("hc")
            .arg("connect")
            .env_remove("HC_TERMINAL_ID")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .context("Cannot start hc connect")?;
        let mut core = Self {
            input: child.stdin.take().unwrap(),
            output: FramedRead::new(
                child.stdout.take().unwrap(),
                LinesCodec::new_with_max_length(24 * 1024 * 1024),
            ),
            _child: child,
            hello: Value::Null,
        };
        core.hello = timeout(
            Duration::from_secs(8),
            core.request("hello", json!({"generation":1})),
        )
        .await??;
        ensure!(
            core.hello["generation"] == 1 && core.hello["core"]["id"].is_string(),
            "Unsupported core"
        );
        Ok(core)
    }

    pub fn local(&self, me: iroh::EndpointId) -> Target {
        Target {
            endpoint: me,
            core: self.hello["core"]["id"].as_str().unwrap().into(),
            generation: 0,
        }
    }

    pub fn check(&self, pin: &Pin) -> Result<()> {
        ensure!(
            pin.valid() && (pin.name.is_some() || self.hello["core"]["id"] == pin.target.core),
            Fault::Paused("Machine changed or disconnected")
        );
        Ok(())
    }

    pub async fn next(&mut self) -> Result<Value> {
        let line = self.output.next().await.context("Core disconnected")??;
        Ok(serde_json::from_str(&line)?)
    }

    pub async fn request(&mut self, method: &str, params: Value) -> Result<Value> {
        if method != "hello" {
            ensure!(
                self.hello["methods"]
                    .as_array()
                    .is_some_and(|list| list.iter().any(|m| m == method)),
                "Unsupported hc capability: {method}"
            );
        }
        let mut line =
            serde_json::to_vec(&json!({"jsonrpc":"2.0","id":1,"method":method,"params":params}))?;
        line.push(b'\n');
        self.input
            .write_all(&line)
            .await
            .with_context(|| Fault::Unknown("hc disconnected.".into()))?;
        let mut response = self
            .next()
            .await
            .with_context(|| Fault::Unknown("hc disconnected.".into()))?;
        ensure!(
            response["id"] == 1
                && (response.get("result").is_some() ^ response.get("error").is_some()),
            Fault::Unknown("Unexpected hc response.".into())
        );
        if let Some(error) = response.get("error") {
            let kind = error["data"]["kind"].as_str().unwrap_or("error");
            let message = error["message"].as_str().unwrap_or("Core request failed");
            if kind == "unavailable" {
                bail!(Fault::Unknown(message.into()));
            }
            bail!("{kind}: {message}");
        }
        Ok(response["result"].take())
    }

    pub async fn call(&mut self, pin: &Pin, method: &str, mut params: Value) -> Result<Value> {
        self.check(pin)?;
        if let Some(name) = &pin.name {
            if method == "machine.connect" {
                params["machine"] = json!(name);
            } else if method.starts_with("terminal.") && method != "terminal.run" {
                let address = text(&params, "terminal")?;
                params["terminal"] = json!(format!("{name}/{address}"));
            } else {
                params["on"] = json!(name);
            }
        }
        let answer = self.request(method, params).await?;
        if method != "machine.connect" {
            self.check(pin).map_err(|e| Fault::Unknown(e.to_string()))?;
        }
        Ok(answer)
    }

    pub async fn utility(&mut self, pin: &Pin, header: Value, bytes: &[u8]) -> Result<Vec<u8>> {
        let mut input = serde_json::to_vec(&header)?;
        ensure!(
            input.len() <= 65536 && bytes.len() <= super::local::CHUNK,
            "Range too large"
        );
        input.push(b'\n');
        input.extend_from_slice(bytes);
        let reply = timeout(
            Duration::from_secs(105),
            self.call(
                pin,
                "machine.exec",
                json!({
                    "argv":["herdrd","local-file"], "input":BASE64.encode(&input), "timeout":90
                }),
            ),
        )
        .await
        .with_context(|| Fault::Unknown("File operation timed out.".into()))??;
        if header["op"] == "archive" && reply["timed_out"] == true {
            bail!(Fault::Unknown(
                "ZIP preparation exceeded 90 seconds. Cancel the transfer and select fewer items."
                    .into()
            ));
        }
        ensure!(
            reply["code"] != 2,
            "File utility unavailable on {}. Check that hc finds this version of herdrd first on PATH.",
            pin.name.as_deref().unwrap_or("the hub")
        );
        exec_bytes(&reply)
    }

    pub async fn metadata(&mut self, pin: &Pin, header: Value) -> Result<Value> {
        let bytes = self.utility(pin, header, &[]).await?;
        serde_json::from_slice(&bytes)
            .with_context(|| Fault::Unknown("Invalid file utility response.".into()))
    }

    pub async fn action(
        &mut self,
        pin: &Pin,
        action: &str,
        id: &str,
        mut p: Value,
        interactive: bool,
    ) -> Result<Value> {
        self.check(pin)?;
        let (method, allowed): (&str, &[&str]) = match action {
            "list" => {
                let result = self.request("terminal.list", json!({"all":true})).await?;
                self.check(pin)?;
                ensure!(
                    pin.listed(&result),
                    "Machine unavailable. Last program list is stale."
                );
                let rows = result["terminals"]
                    .as_array()
                    .context("Invalid program list")?;
                let rows: Vec<_> = rows
                    .iter()
                    .filter(|t| {
                        t["address"]
                            .as_str()
                            .is_some_and(|a| belongs(a, pin.name.as_deref()))
                    })
                    .collect();
                return Ok(json!(rows));
            }
            "status" | "templates" => {
                if pin.name.is_none() {
                    return self
                        .request(
                            if action == "status" {
                                "server.status"
                            } else {
                                "templates.list"
                            },
                            json!({}),
                        )
                        .await;
                }
                let argv = if action == "status" {
                    vec!["hc", "server", "status", "--json"]
                } else {
                    vec!["hc", "templates", "--json"]
                };
                let reply = self
                    .call(pin, "machine.exec", json!({"argv":argv,"timeout":12}))
                    .await?;
                return Ok(serde_json::from_slice(&exec_bytes(&reply)?)?);
            }
            "metrics" => return self.metadata(pin, json!({"op":"metrics"})).await,
            "connect" => ("machine.connect", &[]),
            "run" => (
                "terminal.run",
                &["argv", "line", "name", "cwd", "env", "labels", "keep"],
            ),
            "exec" => (
                "machine.exec",
                &["argv", "line", "env", "cwd", "input", "timeout"],
            ),
            "get" => ("terminal.get", &["terminal"]),
            "read" => ("terminal.read", &["terminal", "lines"]),
            "wait" => ("terminal.wait", &["terminal", "output", "timeout"]),
            "keep" => ("terminal.keep", &["terminal", "keep"]),
            "label" => ("terminal.label", &["terminal", "labels"]),
            "send" => ("terminal.send", &["terminal", "text"]),
            "keys" => ("terminal.keys", &["terminal", "keys"]),
            "interrupt" => ("terminal.interrupt", &["terminal"]),
            "kill" => ("terminal.kill", &["terminal"]),
            "remove" => ("terminal.rm", &["terminal"]),
            "put" => ("terminal.put", &["terminal", "name", "data"]),
            "file" => ("file.read", &["path", "offset", "limit"]),
            "edit" => ("file.edit", &["path", "edits"]),
            "file.create" => {
                let data = BASE64.decode(
                    p["data"]
                        .as_str()
                        .context("Missing file contents")?
                        .as_bytes(),
                )?;
                ensure!(data.len() <= 65536, "Use a transfer for larger files");
                let bytes = self
                    .utility(pin, json!({"op":action, "path":text(&p,"path")?}), &data)
                    .await?;
                return Ok(serde_json::from_slice(&bytes)?);
            }
            "overwrite" => ("file.write", &["path", "data"]),
            "document" => ("doc.get", &[]),
            "save" => ("doc.set", &["version", "value"]),
            "file.rename" | "file.delete" | "file.mkdir" => {
                return self
                    .metadata(
                        pin,
                        json!({"op":action,"path":text(&p,"path")?,
                    "entry":p["entry"],"name":p["name"]}),
                    )
                    .await;
            }
            "browse" => {
                return self
                    .metadata(
                        pin,
                        json!({"op":"list","path":p["path"],"offset":p["offset"],"stamp":p["stamp"]}),
                    )
                    .await;
            }
            "stat" => {
                return self
                    .metadata(pin, json!({"op":"stat","path":text(&p,"path")?}))
                    .await;
            }
            "preview" => {
                let v = self.utility(pin, json!({"op":"read","path":text(&p,"path")?,"offset":p["offset"],"length":p["length"],"version":text(&p,"version")?}), &[]).await?;
                return Ok(json!({"data":BASE64.encode(&v)}));
            }
            _ => bail!("Unsupported dashboard action"),
        };
        ensure!(
            p.as_object()
                .is_some_and(|o| o.keys().all(|k| allowed.contains(&k.as_str()))),
            "Invalid action fields"
        );
        if allowed.contains(&"terminal") {
            ensure!(
                terminal_id(text(&p, "terminal")?),
                "Invalid terminal address"
            );
        }
        if matches!(action, "run" | "exec") {
            ensure!(
                p.get("line").is_none() || (p["line"].is_string() && p.get("argv").is_none()),
                "Choose a command or a shell line"
            );
        }
        if action == "run" {
            p["no_parent"] = json!(true);
            p["wait"] = json!(false);
            if p["labels"].is_null() {
                p["labels"] = json!({});
            }
            ensure!(p["labels"].is_object(), "Invalid labels");
            p["labels"]["herdrd_op"] = json!(id);
        }
        if action == "label" {
            ensure!(
                p["labels"].get("herdrd_op").is_none(),
                "Reserved operation label"
            );
        }
        if action == "send" {
            p["wait"] = json!(false);
        }
        if matches!(action, "file" | "edit" | "overwrite") {
            let facts = self
                .metadata(pin, json!({"op":"stat","path":text(&p,"path")?}))
                .await?;
            p["path"] = facts["path"].clone();
        }
        if action == "read" {
            let lines = p["lines"]
                .as_u64()
                .filter(|n| *n <= 5000)
                .context("Choose up to 5000 lines")?;
            if lines > 0 && !interactive {
                let current = self
                    .call(pin, "terminal.get", json!({"terminal":p["terminal"]}))
                    .await?;
                ensure!(
                    current["state"] == "finished" && current["reason"] != "spawn_pending",
                    "Take control to read live history"
                );
            }
        }
        if action == "wait" {
            p["timeout"] = json!(p["timeout"].as_u64().unwrap_or(60).clamp(1, 600));
        }
        if method.starts_with("doc.") {
            p["name"] = json!("herdrd-dashboard");
        }
        if action == "save" {
            let project = p["value"]
                .as_object()
                .context("Missing workflow document")?;
            for (field, value) in project {
                let valid = match field.as_str() {
                    "notes" => value.is_string(),
                    "presets" => value.as_array().is_some_and(|items| {
                        items.iter().all(|preset| {
                            preset["name"].is_string()
                                && preset["cwd"].is_string()
                                && preset["keep"].is_boolean()
                                && preset["argv"].as_array().is_some_and(|a| {
                                    !a.is_empty() && a.iter().all(Value::is_string)
                                })
                        })
                    }),
                    "favorites" => value.as_array().is_some_and(|items| {
                        items.iter().all(|link| {
                            ["name", "endpoint", "core"]
                                .iter()
                                .all(|&k| link[k].is_string())
                                && ["path", "terminal"]
                                    .iter()
                                    .all(|&k| link.get(k).is_none_or(Value::is_string))
                        })
                    }),
                    _ => false,
                };
                ensure!(valid, "Invalid workflow field: {field}");
            }
        }
        self.call(pin, method, p).await
    }
}

pub fn text<'a>(value: &'a Value, key: &str) -> Result<&'a str> {
    value[key]
        .as_str()
        .filter(|v| !v.is_empty())
        .with_context(|| format!("Missing {key}"))
}

pub fn belongs(address: &str, name: Option<&str>) -> bool {
    match (address.split_once('/'), name) {
        (Some((prefix, id)), Some(peer)) => prefix == peer && terminal_id(id),
        (None, None) => terminal_id(address),
        _ => false,
    }
}

fn exec_bytes(reply: &Value) -> Result<Vec<u8>> {
    ensure!(
        reply["timed_out"] == false && reply["truncated"] == false && reply["code"].is_number(),
        Fault::Unknown("Machine operation did not return a complete result.".into())
    );
    if reply["code"] != 0 {
        let detail = BASE64
            .decode(reply["stderr"].as_str().unwrap_or("").as_bytes())
            .unwrap_or_default();
        let reason = String::from_utf8_lossy(&detail);
        let reason: String = reason.trim().chars().take(400).collect();
        if reply["code"] == super::local::CONFLICT {
            bail!(Fault::Conflict(reason));
        }
        bail!("Machine operation failed: {reason}");
    }
    BASE64
        .decode(reply["stdout"].as_str().unwrap_or("").as_bytes())
        .with_context(|| Fault::Unknown("Invalid machine response.".into()))
}
