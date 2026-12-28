//! Sessionless Streamable HTTP. Only the published 2026-07-28 revision is supported.
mod tools;

use data_encoding::{BASE64, HEXLOWER};
use http::{HeaderMap, Method, StatusCode, header, request::Parts};
use hyper::body::Incoming;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::{Response, Site, body, empty, is_json, json_response, only_header};

const VERSION: &str = "2026-07-28";
const SKILL: &str = include_str!("../../skills/herdrd/SKILL.md");
const URI: &str = "skill://herdrd/SKILL.md";

fn resource() -> Value {
    let description = SKILL
        .lines()
        .find_map(|l| l.strip_prefix("description: "))
        .unwrap();
    json!({"uri":URI,"name":"herdrd","description":description,"mimeType":"text/markdown","size":SKILL.len()})
}

fn skill() -> Value {
    let digest = HEXLOWER.encode(&Sha256::digest(SKILL.as_bytes()));
    json!({"uri":URI,"frontmatter":{"name":"herdrd","description":resource()["description"]},
        "resources":[{"uri":URI,"digest":format!("sha256:{digest}"),"size":SKILL.len()}]})
}

fn matches_headers(headers: &HeaderMap, method: &str, version: &str, params: &Value) -> bool {
    if only_header(headers, "mcp-method") != Some(method)
        || only_header(headers, "mcp-protocol-version") != Some(version)
    {
        return false;
    }
    let expected = match method {
        "tools/call" | "prompts/get" => params["name"].as_str(),
        "resources/read" => params["uri"].as_str(),
        _ => return !headers.contains_key("mcp-name"),
    };
    let (Some(expected), Some(value)) = (expected, only_header(headers, "mcp-name")) else {
        return false;
    };
    if let Some(data) = value
        .strip_prefix("=?base64?")
        .and_then(|v| v.strip_suffix("?="))
    {
        BASE64
            .decode(data.as_bytes())
            .is_ok_and(|v| v == expected.as_bytes())
    } else {
        value == expected
    }
}

fn failure(id: &Value, code: i32, message: &str, data: Option<Value>) -> Response {
    let mut error = json!({"code":code,"message":message});
    if let Some(data) = data {
        error["data"] = data;
    }
    let status = if code == -32601 {
        StatusCode::NOT_FOUND
    } else {
        StatusCode::BAD_REQUEST
    };
    json_response(status, json!({"jsonrpc":"2.0","id":id,"error":error}))
}

fn authorized(headers: &HeaderMap, token: Option<blake3::Hash>) -> bool {
    let Some(expected) = token else { return true };
    only_header(headers, "authorization")
        .and_then(|v| v.split_once(' '))
        .is_some_and(|(scheme, value)| {
            scheme.eq_ignore_ascii_case("bearer") && blake3::hash(value.as_bytes()) == expected
        })
}

pub(super) async fn handle(site: &Site, parts: Parts, input: Incoming) -> Response {
    let Some(mcp) = &site.mcp else {
        return empty(StatusCode::NOT_FOUND);
    };
    let headers = &parts.headers;
    if parts.uri.query().is_some()
        || headers.contains_key(header::ORIGIN)
            && only_header(headers, "origin") != Some(site.origin.trim_end_matches('/'))
    {
        return empty(StatusCode::FORBIDDEN);
    }
    if !authorized(headers, mcp.auth) {
        let mut response = empty(StatusCode::UNAUTHORIZED)?;
        response
            .headers_mut()
            .insert(header::WWW_AUTHENTICATE, "Bearer".parse()?);
        return Ok(response);
    }
    if parts.method != Method::POST {
        let mut response = empty(StatusCode::METHOD_NOT_ALLOWED)?;
        response
            .headers_mut()
            .insert(header::ALLOW, "POST".parse()?);
        return Ok(response);
    }
    if !is_json(headers) {
        return empty(StatusCode::UNSUPPORTED_MEDIA_TYPE);
    }
    let bytes = match body(input).await {
        Ok(bytes) => bytes,
        Err(status) => return empty(status),
    };
    let Ok(request) = serde_json::from_slice::<Value>(&bytes) else {
        return failure(&Value::Null, -32700, "Parse error", None);
    };
    let id = &request["id"];
    let Some(method) = request["method"]
        .as_str()
        .filter(|_| request["jsonrpc"] == "2.0")
    else {
        return failure(&Value::Null, -32600, "Invalid request", None);
    };
    if request.get("id").is_none() && method.starts_with("notifications/") {
        return empty(StatusCode::ACCEPTED);
    }
    if !(id.is_string() || id.is_i64() || id.is_u64()) {
        return failure(&Value::Null, -32600, "Invalid request ID", None);
    }
    let params = &request["params"];
    let meta = &params["_meta"];
    let (Some(version), true) = (
        meta["io.modelcontextprotocol/protocolVersion"].as_str(),
        meta["io.modelcontextprotocol/clientCapabilities"].is_object(),
    ) else {
        return failure(
            id,
            -32602,
            &format!(
                "MCP {VERSION} requires protocolVersion and clientCapabilities in params._meta"
            ),
            None,
        );
    };
    if !matches_headers(headers, method, version, params) {
        return failure(id, -32020, "MCP headers do not match request", None);
    }
    if version != VERSION {
        return failure(
            id,
            -32022,
            "Unsupported protocol version",
            Some(json!({"supported":[VERSION],"requested":version})),
        );
    }
    let mut result = match method {
        "server/discover" => json!({
            "supportedVersions":[VERSION],
            "capabilities":{"tools":{},"resources":{},"extensions":{"io.modelcontextprotocol/skills":{}}},
            "instructions":"Read skill://herdrd/SKILL.md for examples. Start with mesh.status and machine.targets. Use a fresh operation_id for each mutation; inspect outcome after a lost reply."
        }),
        "tools/list" => json!({"tools":*tools::DEFINITIONS}),
        "tools/call" => {
            let name = params["name"].as_str().unwrap();
            let Some(tool) = tools::DEFINITIONS.iter().find(|t| t["name"] == name) else {
                return failure(id, -32602, "Unknown tool", None);
            };
            let args = params
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));
            let start = args["start"].as_u64().unwrap_or(0) as usize;
            let answer = tools::call(site, name, tool, args).await;
            let (text, error) = match answer {
                Ok(v) => (tools::bounded(v, start), false),
                Err(e) => (format!("{e:#}").chars().take(1024).collect(), true),
            };
            json!({"content":[{"type":"text","text":text}],"isError":error})
        }
        "skills/list" => json!({"skills":[skill()]}),
        "skills/get" if params["uri"] == URI => json!({"skill":skill()}),
        "resources/list" => json!({"resources":[resource()]}),
        "resources/templates/list" => json!({"resourceTemplates":[]}),
        "resources/read" if params["uri"] == URI => {
            json!({"contents":[{"uri":URI,"mimeType":"text/markdown","text":SKILL}]})
        }
        "resources/read" | "skills/get" => return failure(id, -32602, "Unknown resource", None),
        _ => return failure(id, -32601, "Method not found", None),
    };
    result["resultType"] = json!("complete");
    result["_meta"] = json!({"io.modelcontextprotocol/serverInfo":{"name":"herdrd","version":env!("CARGO_PKG_VERSION")}});
    if method != "tools/call" {
        result["ttlMs"] = json!(300_000);
        result["cacheScope"] = json!("public");
    }
    json_response(
        StatusCode::OK,
        json!({"jsonrpc":"2.0","id":id,"result":result}),
    )
}

#[test]
fn mcp_binds_the_token_and_call_to_one_header_set() {
    let token = Some(blake3::hash(b"operator"));
    let mut headers = HeaderMap::new();
    headers.insert("cookie", "__Secure-herdrd=operator".parse().unwrap());
    assert!(!authorized(&headers, token));
    headers.insert("authorization", "Bearer operator".parse().unwrap());
    assert!(authorized(&headers, token));
    headers.append("authorization", "Bearer wrong".parse().unwrap());
    assert!(!authorized(&headers, token));
    headers.insert("mcp-method", "tools/call".parse().unwrap());
    headers.insert("mcp-protocol-version", VERSION.parse().unwrap());
    headers.insert("mcp-name", "=?base64?bWVzaA==?=".parse().unwrap());
    assert!(matches_headers(
        &headers,
        "tools/call",
        VERSION,
        &json!({"name":"mesh"})
    ));
    assert!(!matches_headers(
        &headers,
        "tools/call",
        VERSION,
        &json!({"name":"update"})
    ));
}
