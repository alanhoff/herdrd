use std::sync::LazyLock;

use anyhow::{Context, Result, bail, ensure};
use data_encoding::BASE64;
use serde_json::{Value, json};

use super::Site;
use crate::{
    admin::{self, Request},
    dashboard::core::text,
    registry::Target,
    templates, update,
};

fn tool(name: &str, description: &str, actions: &str, fields: &str) -> Value {
    let mut properties = json!({"start":{"type":"integer","minimum":0}});
    let mut required = vec![];
    if !actions.is_empty() {
        properties["action"] =
            json!({"type":"string","enum":actions.split_whitespace().collect::<Vec<_>>()});
        required.push("action");
    }
    for key in fields.split_whitespace() {
        properties[key] = match key {
            "target" => {
                json!({"type":"object","required":["endpoint","core","generation"],"properties":{
                "endpoint":{"type":"string"},"core":{"type":"string"},"generation":{"type":"integer"}}})
            }
            "operation_id" => json!({"type":"string","pattern":"^[0-9a-f]{32}$"}),
            "env" | "labels" | "value" | "entry" | "to" => json!({"type":"object"}),
            "argv" | "keys" => json!({"type":"array","items":{"type":"string"}}),
            "edits" => json!({"type":"array","items":{"type":"object"}}),
            "timeout" | "offset" | "limit" | "lines" | "version"
                if name != "file" || key != "version" =>
            {
                json!({"type":"integer","minimum":0})
            }
            "keep" => json!({"type":"boolean"}),
            "policy" => json!({"type":"string","enum":["cancel","both","replace"]}),
            _ => json!({"type":"string"}),
        };
    }
    if matches!(
        name,
        "program" | "terminal" | "file" | "workflow" | "outcome"
    ) {
        required.push("target");
    }
    if name == "outcome" {
        required.push("operation_id");
    }
    if name == "terminal" {
        required.push("terminal");
    }
    json!({"name":name,"description":description,
        "inputSchema":{"type":"object","properties":properties,"required":required,"additionalProperties":false}})
}

pub(super) static DEFINITIONS: LazyLock<Vec<Value>> = LazyLock::new(|| {
    vec![
        tool(
            "mesh",
            "Health, membership and access. Invite expires e.g. 10m. Revoke by full endpoint ID.",
            "status doctor members ping invite revoke",
            "name expires endpoint",
        ),
        tool(
            "machine",
            "List targets first. Other actions use the exact target. Connect needs operation_id.",
            "targets status metrics templates connect",
            "target operation_id",
        ),
        tool(
            "program",
            "List programs or agents. Run a persistent argv, exec a bounded command, or launch an agent by template and task. Use line only for a shell.",
            "list agents run exec agent",
            "target operation_id argv line name cwd env labels keep stdin timeout template task",
        ),
        tool(
            "terminal",
            "Use a bare terminal ID. Read screen with lines=0. Wait for output or exit. Mutations need operation_id.",
            "get read wait send keys interrupt kill remove label keep",
            "target operation_id terminal lines output timeout text keys labels keep",
        ),
        tool(
            "file",
            "Browse or edit files. Read text by line, bytes by version and byte range. Create or overwrite with text or base64 data. Rename/delete require a listed entry.",
            "browse stat read bytes create edit overwrite mkdir rename delete",
            "target operation_id path entry name offset limit version edits text data",
        ),
        tool(
            "transfer",
            "Copy a file from target/path to {target,path}. Control a copy by id and source target.",
            "list copy pause resume cancel",
            "target operation_id path to policy id",
        ),
        tool(
            "workflow",
            "Read or save the target's dashboard notes, presets and favorites. Save requires current version and complete value.",
            "get save",
            "target operation_id version value",
        ),
        tool(
            "template",
            "Manage shared hc Markdown. Put replaces same-name local files. Remove deletes managed copies.",
            "list get put remove",
            "name content",
        ),
        tool(
            "update",
            "Upgrade herdrd and hc on this server or one pinned peer. Peer requires operation_id and returns a retained terminal. Services may restart.",
            "server peer",
            "target operation_id",
        ),
        tool(
            "outcome",
            "Look up an operation_id without reissuing the action. Use start to page large results.",
            "",
            "target operation_id",
        ),
    ]
});

pub(super) fn bounded(value: Value, start: usize) -> String {
    let text = match value {
        Value::String(s) => s,
        v => v.to_string(),
    };
    if start == 0 && text.len() <= 8192 {
        return text;
    }
    let start = text.floor_char_boundary(start.min(text.len()));
    let end = text.floor_char_boundary((start + 8192).min(text.len()));
    json!({"slice":&text[start..end],"start":start,"next":(end < text.len()).then_some(end),"bytes":text.len()}).to_string()
}

fn validate(tool: &Value, args: &Value) -> Result<()> {
    let schema = &tool["inputSchema"];
    for name in schema["required"].as_array().unwrap() {
        let name = name.as_str().unwrap();
        ensure!(args.get(name).is_some(), "Missing {name}");
    }
    for (field, value) in args.as_object().context("Expected an arguments object")? {
        let spec = &schema["properties"][field];
        let valid = match spec["type"].as_str() {
            Some("string") => value.is_string(),
            Some("integer") => value.is_u64(),
            Some("boolean") => value.is_boolean(),
            Some("object") => value.is_object(),
            Some("array") => value.as_array().is_some_and(|a| {
                !a.is_empty()
                    && a.iter().all(|v| {
                        if field == "edits" {
                            v.is_object()
                        } else {
                            v.is_string()
                        }
                    })
            }),
            _ => false,
        };
        ensure!(
            valid
                && spec["enum"]
                    .as_array()
                    .is_none_or(|opts| opts.contains(value)),
            "Invalid {field}"
        );
    }
    Ok(())
}

fn decode_output(result: &mut Value) {
    for key in ["stdout", "stderr"] {
        if let Some(encoded) = result[key].as_str()
            && let Ok(bytes) = BASE64.decode(encoded.as_bytes())
        {
            result[key] = match String::from_utf8(bytes) {
                Ok(s) => json!(s),
                Err(_) => json!({"base64":encoded}),
            };
        }
    }
}

pub(super) async fn call(site: &Site, name: &str, tool: &Value, mut args: Value) -> Result<Value> {
    validate(tool, &args)?;
    let object = args.as_object_mut().unwrap();
    let action = object.remove("action").unwrap_or_default();
    let action = action.as_str().unwrap_or("");
    let start = object.remove("start").and_then(|v| v.as_u64()).unwrap_or(0);
    let target: Option<Target> = object
        .remove("target")
        .map(serde_json::from_value)
        .transpose()?;
    let operation = object.remove("operation_id");
    let op = operation.as_ref().and_then(Value::as_str);
    ensure!(
        start == 0
            || matches!(
                (name, action),
                ("mesh", "status" | "doctor" | "members")
                    | ("template", "list" | "get")
                    | ("machine", "targets" | "status" | "metrics" | "templates")
                    | ("program", "list" | "agents")
                    | ("terminal", "get" | "read")
                    | ("file", "stat" | "browse" | "read" | "bytes")
                    | ("transfer", "list")
                    | ("workflow", "get")
                    | ("outcome", _)
            ),
        "Use outcome to page a mutation result"
    );
    let operator = site
        .live
        .lock()
        .unwrap()
        .operator
        .clone()
        .context("Mesh unavailable")?;
    if name == "mesh" || name == "template" {
        let request = match (name, action) {
            ("mesh", "status") => Request::Status { json: true },
            ("mesh", "doctor") => Request::Doctor { json: true },
            ("mesh", "members") => Request::Members { json: true },
            ("mesh", "ping") => Request::Ping {
                name: text(&args, "name")?.into(),
                json: true,
            },
            ("mesh", "invite") => Request::Invite {
                name: args["name"].as_str().map(String::from),
                expires: admin::expiry(args["expires"].as_str().unwrap_or("10m"))
                    .map_err(anyhow::Error::msg)?,
            },
            ("mesh", "revoke") => {
                let id = text(&args, "endpoint")?;
                ensure!(
                    id.parse::<iroh::EndpointId>()?.to_string() == id,
                    "Expected full endpoint ID"
                );
                Request::Revoke {
                    target: id.to_owned(),
                }
            }
            ("template", _) => {
                args["action"] = json!(action);
                Request::Templates(serde_json::from_value::<templates::Command>(args)?)
            }
            _ => bail!("Unknown mesh action"),
        };
        return Ok(operator.dispatch(request).await?.result);
    }
    if name == "update" && action == "server" {
        ensure!(
            target.is_none() && op.is_none(),
            "Server update takes no target or operation_id"
        );
        return update::update().await;
    }
    let token = site.mcp.as_ref().unwrap().auth;
    let owner = blake3::derive_key(
        "herdrd MCP operator v1",
        token.as_ref().map_or(&[][..], |h| h.as_bytes()),
    );
    let hub = site.workspace(Some(owner.into()))?;
    let command = match (name, action) {
        ("machine", "targets") => {
            ensure!(target.is_none(), "Omit target");
            "targets"
        }
        ("machine", _) | ("terminal", _) => action,
        ("program", "agents") => "list",
        ("program", "agent") => {
            let template = text(&args, "template")?;
            let task = text(&args, "task")?;
            let available = hub
                .invoke("templates", target.clone(), None, json!({}))
                .await?;
            ensure!(
                available["templates"].as_array().is_some_and(|a| a
                    .iter()
                    .any(|v| v["name"] == template && v["error"].is_null())),
                "Template unavailable on target"
            );
            args = json!({"argv":[template,task], "cwd":args["cwd"]});
            "run"
        }
        ("program", "run" | "exec") => {
            ensure!(
                args["argv"].is_array() ^ args["line"].is_string(),
                "Use argv or line, not both"
            );
            if action == "exec" {
                let timeout = args["timeout"].as_u64().unwrap_or(60);
                ensure!(
                    (1..=600).contains(&timeout),
                    "Use a timeout of 1–600 seconds"
                );
                args["timeout"] = json!(timeout);
                if let Some(input) = args.as_object_mut().unwrap().remove("stdin") {
                    args["input"] = json!(BASE64.encode(input.as_str().unwrap().as_bytes()));
                }
            }
            action
        }
        ("program", "list") => "list",
        ("file", "browse" | "stat") => action,
        ("file", "mkdir") => "file.mkdir",
        ("file", "rename") => "file.rename",
        ("file", "delete") => "file.delete",
        ("file", "read") => {
            if args["offset"].is_null() {
                args["offset"] = json!(1);
            }
            args["limit"] = json!(args["limit"].as_u64().unwrap_or(100).clamp(1, 500));
            "file"
        }
        ("file", "bytes") => {
            args["length"] = json!(args["limit"].as_u64().unwrap_or(3072).clamp(1, 65536));
            if args["offset"].is_null() {
                args["offset"] = json!(0);
            }
            "preview"
        }
        ("file", "create" | "overwrite") => {
            ensure!(
                args["text"].is_string() ^ args["data"].is_string(),
                "Use text or base64 data"
            );
            let bytes = if let Some(s) = args["text"].as_str() {
                s.as_bytes().to_owned()
            } else {
                BASE64.decode(args["data"].as_str().unwrap().as_bytes())?
            };
            ensure!(bytes.len() <= 65536, "Use a transfer for more than 64 KiB");
            args = json!({"path":text(&args,"path")?,"data":BASE64.encode(&bytes)});
            if action == "create" {
                "file.create"
            } else {
                "overwrite"
            }
        }
        ("file", "edit") => {
            ensure!(
                args["edits"].is_array() && serde_json::to_vec(&args["edits"])?.len() <= 65536,
                "Supply up to 64 KiB of edits"
            );
            "edit"
        }
        ("transfer", "copy") => {
            let path = text(&args, "path")?;
            ensure!(
                args["to"]["target"].is_object() && args["to"]["path"].is_string(),
                "Choose destination target and path"
            );
            args = json!({"from":{"target":target,"path":path},"to":args["to"],
                "name":path.rsplit(['/', '\\']).next().unwrap(),"policy":args["policy"].as_str().unwrap_or("cancel")});
            "transfer.begin"
        }
        ("transfer", "list") => "transfer.list",
        ("transfer", "pause") => "transfer.pause",
        ("transfer", "resume") => "transfer.resume",
        ("transfer", "cancel") => "transfer.cancel",
        ("workflow", "get") => "document",
        ("workflow", "save") => {
            ensure!(
                args["version"].is_u64() && args["value"].is_object(),
                "Supply version and value"
            );
            "save"
        }
        ("outcome", _) => "receipt",
        ("update", "peer") => "update",
        _ => bail!("Unknown action"),
    };
    if command == "read" && args["lines"].is_null() {
        args["lines"] = json!(0);
    }
    let mut result = hub.invoke(command, target, op, args).await?;
    if command == "file" {
        ensure!(
            result["text"].as_str().is_none_or(|s| s.len() <= 65536),
            "Text exceeds 64 KiB. Request fewer lines or use bytes with a version from stat."
        );
    }
    if command == "exec" || command == "receipt" {
        decode_output(&mut result);
    }
    if command == "list"
        && let Some(rows) = result.as_array_mut()
    {
        rows.retain(|v| action != "agents" || v["template"].is_string());
        for row in rows {
            let operation = row["labels"]["herdrd_op"].as_str().map(str::to_owned);
            if let Some(fields) = row.as_object_mut() {
                fields.retain(|key, v| {
                    !v.is_null()
                        && v.as_str() != Some("")
                        && matches!(
                            key.as_str(),
                            "address"
                                | "name"
                                | "state"
                                | "reason"
                                | "template"
                                | "title"
                                | "status"
                                | "exit_code"
                                | "signal"
                        )
                });
                if let Some(id) = operation {
                    fields.insert("operation_id".into(), Value::String(id));
                }
            }
        }
    }
    Ok(result)
}
