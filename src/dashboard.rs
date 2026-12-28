use std::{
    collections::HashMap,
    sync::{Arc, LazyLock, Mutex},
    time::{Duration, Instant, SystemTime},
};

use anyhow::{Context, Result, ensure};
use data_encoding::HEXLOWER;
use http::{HeaderMap, Method, StatusCode, header};
use http_body_util::{BodyExt, Full, Limited};
use hyper::body::Incoming;
use iroh_relay::server::http_server::{BytesBody, HyperResult};
use serde_json::{Value, json};
use static_files::Resource;
use tokio_util::{sync::CancellationToken, task::TaskTracker};

mod core;
mod local;
mod mcp;
mod sso;
mod stream;
mod terminal;
mod transfer;

pub use local::local_file;
use stream::Workspace;

use crate::{
    admin::{self, Live, Operator, Request},
    config::{Dashboard, DashboardAuth, Enrollment, Mcp},
    registry::Bindings,
    templates, update,
};

const SESSION: &str = "/dashboard/api/session";
const STATE: &str = "/dashboard/api/state";
const INVITE: &str = "/dashboard/api/invite";
const REVOKE: &str = "/dashboard/api/revoke";
const PING: &str = "/dashboard/api/ping";
const TEMPLATES: &str = "/dashboard/api/templates";
const UPDATE: &str = "/dashboard/api/update";
const COOKIE: &str = "__Secure-herdrd";
const LIFETIME: Duration = Duration::from_secs(8 * 60 * 60);

static ASSETS: LazyLock<HashMap<&str, Resource>> =
    LazyLock::new(|| include!(concat!(env!("OUT_DIR"), "/dashboard.rs")));

#[derive(Default)]
struct Sessions {
    tokens: HashMap<blake3::Hash, Session>,
    failures: Vec<Instant>,
}

#[derive(Clone, Default)]
struct Session {
    expires: Option<(Instant, SystemTime)>,
    logout: CancellationToken,
}

impl Session {
    fn valid(&self) -> bool {
        if self
            .expires
            .is_some_and(|(end, wall)| end <= Instant::now() || wall <= SystemTime::now())
        {
            self.logout.cancel();
        }
        !self.logout.is_cancelled()
    }

    async fn ended(&self) {
        if let Some((end, _)) = self.expires {
            // A monotonic clock can pause during system suspend.
            while self.valid() {
                tokio::select! {
                    _ = self.logout.cancelled() => break,
                    _ = tokio::time::sleep(end.saturating_duration_since(Instant::now()).min(Duration::from_secs(1))) => {}
                }
            }
        } else {
            self.logout.cancelled().await;
        }
    }
}

fn session_id(headers: &HeaderMap) -> Option<blake3::Hash> {
    let cookies = headers.get(header::COOKIE)?.to_str().ok()?;
    cookies.split(';').find_map(|cookie| {
        let (name, value) = cookie.trim().split_once('=')?;
        (name == COOKIE).then(|| blake3::hash(value.as_bytes()))
    })
}

fn cookie(token: &str, age: u64) -> String {
    format!(
        "{COOKIE}={token}; Path=/dashboard/api/; Max-Age={age}; Secure; HttpOnly; SameSite=Strict"
    )
}

async fn operate(operator: &Operator, path: &str, headers: &HeaderMap) -> Result<Value> {
    // A cross-origin form cannot submit the custom headers required for each action.
    let field = |name: &str| {
        headers
            .get(name)
            .and_then(|value| value.to_str().ok())
            .filter(|value| !value.is_empty())
            .context("missing dashboard field")
    };
    let request = match path {
        STATE => {
            let status = operator
                .dispatch(Request::Status { json: true })
                .await?
                .result;
            let members = if status["control"]["active"] == true {
                operator
                    .dispatch(Request::Members { json: true })
                    .await?
                    .result
            } else {
                Value::Null
            };
            return Ok(json!({"status": status, "members": members}));
        }
        INVITE => Request::Invite {
            name: Some(field("x-herdrd-name")?.to_owned()),
            expires: admin::expiry(field("x-herdrd-expires")?).map_err(anyhow::Error::msg)?,
        },
        REVOKE => {
            let id = field("x-herdrd-id")?;
            ensure!(
                id.parse::<iroh::EndpointId>()?.to_string() == id,
                "expected a full endpoint ID"
            );
            Request::Revoke {
                target: id.to_owned(),
            }
        }
        PING => Request::Ping {
            name: field("x-herdrd-name")?.to_owned(),
            json: true,
        },
        _ => unreachable!(),
    };
    Ok(operator.dispatch(request).await?.result)
}

type Response = HyperResult<http::Response<BytesBody>>;

fn empty(status: StatusCode) -> Response {
    Ok(http::Response::builder()
        .status(status)
        .header(header::CACHE_CONTROL, "no-store")
        .body::<BytesBody>(Box::new(Full::default()))?)
}

fn json_response(status: StatusCode, data: Value) -> Response {
    Ok(http::Response::builder()
        .status(status)
        .header(header::CACHE_CONTROL, "no-store")
        .header(header::CONTENT_TYPE, "application/json")
        .body::<BytesBody>(Box::new(Full::new(serde_json::to_vec(&data)?.into())))?)
}

fn only_header<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    let mut values = headers.get_all(name).iter();
    let value = values.next()?.to_str().ok()?;
    values.next().is_none().then_some(value)
}

fn is_json(headers: &HeaderMap) -> bool {
    only_header(headers, "content-type").is_some_and(|s| {
        s.split(';')
            .next()
            .unwrap()
            .trim()
            .eq_ignore_ascii_case("application/json")
    })
}

async fn body(body: Incoming) -> Result<hyper::body::Bytes, StatusCode> {
    tokio::time::timeout(
        Duration::from_secs(10),
        Limited::new(body, 1024 * 1024).collect(),
    )
    .await
    .map_err(|_| StatusCode::REQUEST_TIMEOUT)?
    .map(|b| b.to_bytes())
    .map_err(|_| StatusCode::PAYLOAD_TOO_LARGE)
}

enum Gate {
    Open,
    Password {
        verifier: blake3::Hash,
        owner: blake3::Hash,
        sessions: Mutex<Sessions>,
    },
    Sso(sso::Gateway),
}

impl Sessions {
    fn login(&mut self, expected: blake3::Hash, headers: &HeaderMap) -> Response {
        let Some(credentials) =
            only_header(headers, "authorization").and_then(|v| v.strip_prefix("Basic "))
        else {
            return empty(StatusCode::UNAUTHORIZED);
        };
        let now = Instant::now();
        self.failures
            .retain(|t| now.duration_since(*t) < Duration::from_secs(30));
        if self.failures.len() >= 5 {
            let mut response = empty(StatusCode::TOO_MANY_REQUESTS)?;
            response
                .headers_mut()
                .insert(header::RETRY_AFTER, 30.into());
            return Ok(response);
        }
        if blake3::hash(credentials.as_bytes()) != expected {
            self.failures.push(now);
            return empty(StatusCode::UNAUTHORIZED);
        }
        self.failures.clear();
        self.tokens.retain(|_, session| session.valid());
        let token = HEXLOWER.encode(&rand::random::<[u8; 32]>());
        self.tokens.insert(
            blake3::hash(token.as_bytes()),
            Session {
                expires: Some((now + LIFETIME, SystemTime::now() + LIFETIME)),
                logout: CancellationToken::new(),
            },
        );
        let mut response = empty(StatusCode::NO_CONTENT)?;
        response.headers_mut().insert(
            header::SET_COOKIE,
            cookie(&token, LIFETIME.as_secs()).parse()?,
        );
        Ok(response)
    }

    fn logout(&mut self, headers: &HeaderMap) -> Response {
        if let Some(id) = session_id(headers)
            && let Some(session) = self.tokens.remove(&id)
        {
            session.logout.cancel();
        }
        let mut response = empty(StatusCode::NO_CONTENT)?;
        response
            .headers_mut()
            .insert(header::SET_COOKIE, cookie("", 0).parse()?);
        Ok(response)
    }
}

pub struct Site {
    gate: Option<Gate>,
    mcp: Option<Mcp>,
    origin: String,
    browser_origin: String,
    enrollment: Enrollment,
    live: Arc<Mutex<Live>>,
    bindings: Option<Bindings>,
    workspaces: Mutex<HashMap<Option<blake3::Hash>, (Instant, Arc<Workspace>)>>,
    tasks: TaskTracker,
    stop: CancellationToken,
}

impl Site {
    pub fn new(
        dashboard: Option<Dashboard>,
        mcp: Option<Mcp>,
        origin: &str,
        enrollment: Enrollment,
        client: reqwest::Client,
        live: Arc<Mutex<Live>>,
        bindings: Option<Bindings>,
        tasks: TaskTracker,
        stop: CancellationToken,
    ) -> Result<Arc<Self>> {
        let mut browser_origin = origin.trim_end_matches('/').to_owned();
        let gate = if let Some(dashboard) = dashboard {
            if let Some(origin) = dashboard.origin {
                browser_origin = origin;
            }
            log::info!("dashboard: {browser_origin}/dashboard");
            Some(match dashboard.auth {
                DashboardAuth::Open => Gate::Open,
                DashboardAuth::Password { verifier, operator } => Gate::Password {
                    verifier,
                    owner: operator,
                    sessions: Mutex::default(),
                },
                DashboardAuth::Sso(settings) => Gate::Sso(sso::Gateway::new(settings, client)?),
            })
        } else {
            None
        };
        if mcp.as_ref().is_some_and(|m| m.http_bind.is_none()) {
            log::info!("MCP: {origin}mcp");
        }
        Ok(Arc::new(Self {
            gate,
            mcp,
            origin: origin.into(),
            browser_origin,
            enrollment,
            live,
            bindings,
            workspaces: Mutex::default(),
            tasks,
            stop,
        }))
    }

    fn workspace(&self, owner: Option<blake3::Hash>) -> Result<Arc<Workspace>> {
        let bindings = self.bindings.clone().context("Requires a named hub")?;
        let mut workspaces = self.workspaces.lock().unwrap();
        workspaces.retain(|_, (last, w)| last.elapsed() < LIFETIME || Arc::strong_count(w) > 1);
        if let Some((last, workspace)) = workspaces.get_mut(&owner) {
            *last = Instant::now();
            return Ok(workspace.clone());
        }
        let workspace = Workspace::new(
            bindings,
            self.live.clone(),
            owner,
            self.stop.clone(),
            self.tasks.clone(),
        )?;
        workspaces.insert(owner, (Instant::now(), workspace.clone()));
        Ok(workspace)
    }

    async fn write(&self, operator: &Operator, path: &str, bytes: &[u8]) -> Result<Value> {
        if path == TEMPLATES {
            let cmd: templates::Command =
                serde_json::from_slice(bytes).context("invalid template request")?;
            return Ok(operator.dispatch(Request::Templates(cmd)).await?.result);
        }
        ensure!(
            serde_json::from_slice::<Value>(bytes)? == json!({}),
            "expected an empty object"
        );
        update::update().await
    }

    pub async fn handle(self: Arc<Self>, req: http::Request<Incoming>) -> Response {
        let (parts, body_stream) = req.into_parts();
        let headers = &parts.headers;
        let path = parts.uri.path();
        if path == "/mcp" {
            if self.mcp.as_ref().is_some_and(|m| m.http_bind.is_some()) {
                return empty(StatusCode::NOT_FOUND);
            }
            return mcp::handle(&self, parts, body_stream).await;
        }
        let Some(gate) = &self.gate else {
            return empty(StatusCode::NOT_FOUND);
        };
        let mut owner = None;
        let mut session = Session::default();
        if let Gate::Sso(gateway) = gate {
            let Ok((verified, access)) = gateway.verify(headers).await else {
                return empty(StatusCode::FORBIDDEN);
            };
            owner = Some(verified);
            session = access;
        }
        if matches!(parts.method, Method::GET | Method::HEAD) {
            let file = match path {
                "/dashboard" | "/dashboard/" => "index.html",
                _ => path.strip_prefix("/dashboard/").unwrap_or(""),
            };
            if let Some(file) = ASSETS.get(file) {
                return Ok(http::Response::builder()
                    .header(header::CONTENT_TYPE, file.mime_type)
                    .header(header::CACHE_CONTROL, "no-store")
                    .header(
                        header::CONTENT_SECURITY_POLICY,
                        "frame-ancestors 'none'; base-uri 'none'",
                    )
                    .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
                    .body::<BytesBody>(Box::new(Full::new(file.data.into())))?);
            }
        }
        if parts.uri.query().is_some() {
            return empty(StatusCode::FORBIDDEN);
        }
        if let Gate::Password {
            verifier,
            owner: id,
            sessions,
        } = gate
        {
            let mut store = sessions.lock().unwrap();
            if path == SESSION {
                return match parts.method {
                    Method::POST => store.login(*verifier, headers),
                    Method::DELETE => store.logout(headers),
                    _ => empty(StatusCode::METHOD_NOT_ALLOWED),
                };
            }
            let Some(valid) = session_id(headers)
                .and_then(|id| store.tokens.get(&id))
                .filter(|s| s.valid())
            else {
                let mut response = empty(StatusCode::UNAUTHORIZED)?;
                response
                    .headers_mut()
                    .insert("x-herdrd-login", "password".parse()?);
                return Ok(response);
            };
            owner = Some(*id);
            session = valid.clone();
        }
        let same_origin = only_header(headers, "origin") == Some(&self.browser_origin);
        if parts.method == Method::GET && path == "/dashboard/api/stream" {
            if !same_origin {
                return empty(StatusCode::FORBIDDEN);
            }
            if self.bindings.is_none() {
                return empty(StatusCode::NOT_FOUND);
            }
            return stream::upgrade(
                http::Request::from_parts(parts, body_stream),
                self.workspace(owner)?,
                session,
            );
        }
        let Some(operator) = self.live.lock().unwrap().operator.clone() else {
            return empty(StatusCode::SERVICE_UNAVAILABLE);
        };
        let result = match (&parts.method, path) {
            (&Method::GET, STATE) => operate(&operator, path, headers).await,
            (&Method::POST, INVITE | REVOKE | PING) => {
                if !same_origin
                    && (headers.contains_key(header::ORIGIN) || matches!(gate, Gate::Sso(_)))
                {
                    return empty(StatusCode::FORBIDDEN);
                }
                operate(&operator, path, headers).await
            }
            (&Method::POST, TEMPLATES | UPDATE) => {
                if !same_origin || !is_json(headers) {
                    return empty(StatusCode::FORBIDDEN);
                }
                let bytes = match body(body_stream).await {
                    Ok(bytes) => bytes,
                    Err(status) => return empty(status),
                };
                if !session.valid() {
                    return empty(StatusCode::FORBIDDEN);
                }
                self.write(&operator, path, &bytes).await
            }
            _ => return empty(StatusCode::NOT_FOUND),
        };
        match result {
            Ok(mut data) => {
                if path == STATE {
                    data["authenticated"] = json!(matches!(gate, Gate::Password { .. }));
                    if matches!(gate, Gate::Sso(_)) {
                        data["sso"] = json!(owner.unwrap().to_hex().as_str());
                    }
                    data["origin"] = json!(self.origin);
                    data["browser_origin"] = json!(self.browser_origin);
                    data["enrollment"] = json!(if self.enrollment == Enrollment::Invite {
                        "invite"
                    } else {
                        "shared"
                    });
                }
                json_response(StatusCode::OK, data)
            }
            Err(e) => json_response(StatusCode::BAD_REQUEST, json!({"error": e.to_string()})),
        }
    }
}
