use std::{
    collections::HashMap,
    sync::{Arc, LazyLock, Mutex},
    time::{Duration, Instant, SystemTime},
};

use anyhow::{Context, Result, ensure};
use data_encoding::HEXLOWER;
use http::{HeaderMap, Method, StatusCode, header};
use http_body_util::Full;
use iroh_relay::server::http_server::{BytesBody, Handlers};
use serde_json::{Value, json};
use static_files::Resource;
use tokio_util::sync::CancellationToken;

mod core;
mod local;
mod stream;
mod terminal;
mod transfer;

pub use local::local_file;
pub use stream::Workspace;

use crate::{
    admin::{self, Live, Operator, Request},
    config::{Dashboard, Enrollment},
};

const SESSION: &str = "/dashboard/api/session";
const STATE: &str = "/dashboard/api/state";
const INVITE: &str = "/dashboard/api/invite";
const REVOKE: &str = "/dashboard/api/revoke";
const PING: &str = "/dashboard/api/ping";
const COOKIE: &str = "__Secure-herdrd";
const LIFETIME: Duration = Duration::from_secs(8 * 60 * 60);

// Iroh registers exact, static paths, including the content-hashed NSH filenames.
static ASSETS: LazyLock<Vec<(String, Resource)>> = LazyLock::new(|| {
    let files = include!(concat!(env!("OUT_DIR"), "/dashboard.rs"));
    files
        .into_iter()
        .map(|(name, file)| (format!("/dashboard/{name}"), file))
        .collect()
});

#[derive(Default)]
struct Sessions {
    tokens: HashMap<blake3::Hash, Session>,
    failures: Vec<Instant>,
}

#[derive(Clone)]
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

fn access(sessions: &Option<Arc<Mutex<Sessions>>>, headers: &HeaderMap) -> Option<Session> {
    match sessions {
        None => Some(Session {
            expires: None,
            logout: CancellationToken::new(),
        }),
        Some(store) => store
            .lock()
            .unwrap()
            .tokens
            .get(&session_id(headers)?)
            .filter(|s| s.valid())
            .cloned(),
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

pub fn register(
    routes: &mut Handlers,
    dashboard: Dashboard,
    live: Arc<Mutex<Live>>,
    origin: &str,
    enrollment: Enrollment,
    workspace: Option<Arc<Workspace>>,
) {
    for (path, file) in ASSETS.iter() {
        let paths: &[&'static str] = if path == "/dashboard/index.html" {
            &["/dashboard", "/dashboard/"]
        } else {
            &[path]
        };
        for &path in paths {
            for method in [Method::GET, Method::HEAD] {
                routes.insert(
                    (method, path),
                    Box::new(move |_, response| {
                        Ok(response
                            .header(header::CONTENT_TYPE, file.mime_type)
                            .header(
                                header::CONTENT_SECURITY_POLICY,
                                "frame-ancestors 'none'; base-uri 'none'",
                            )
                            .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
                            .body::<BytesBody>(Box::new(Full::new(file.data.into())))?)
                    }),
                );
            }
        }
    }

    let sessions = dashboard
        .auth
        .map(|_| Arc::new(Mutex::new(Sessions::default())));
    if let Some(workspace) = workspace {
        stream::register(routes, origin, workspace, sessions.clone());
    }
    for (method, path) in [
        (Method::GET, STATE),
        (Method::POST, INVITE),
        (Method::POST, REVOKE),
        (Method::POST, PING),
    ] {
        let live = live.clone();
        let sessions = sessions.clone();
        let origin = origin.to_owned();
        let previous = routes.insert(
            (method, path),
            Box::new(move |req, response| {
                let response = response.header(header::CACHE_CONTROL, "no-store");
                if access(&sessions, req.headers()).is_none() {
                    return Ok(response
                        .status(StatusCode::UNAUTHORIZED)
                        .body::<BytesBody>(Box::new(Full::default()))?);
                }
                let Some(operator) = live.lock().unwrap().operator.clone() else {
                    return Ok(response
                        .status(StatusCode::SERVICE_UNAVAILABLE)
                        .body::<BytesBody>(Box::new(Full::default()))?);
                };
                // Iroh handlers are synchronous. Don't hold a runtime worker or lock across dispatch.
                let result = tokio::task::block_in_place(|| {
                    tokio::runtime::Handle::current().block_on(operate(
                        &operator,
                        path,
                        req.headers(),
                    ))
                });
                let (status, body) = match result {
                    Ok(mut data) => {
                        if path == STATE {
                            data["authenticated"] = json!(sessions.is_some());
                            data["origin"] = json!(origin);
                            data["enrollment"] = json!(if enrollment == Enrollment::Invite {
                                "invite"
                            } else {
                                "shared"
                            });
                        }
                        (StatusCode::OK, data)
                    }
                    Err(error) => (StatusCode::BAD_REQUEST, json!({"error": error.to_string()})),
                };
                Ok(response
                    .status(status)
                    .header(header::CONTENT_TYPE, "application/json")
                    .body::<BytesBody>(Box::new(Full::new(serde_json::to_vec(&body)?.into())))?)
            }),
        );
        assert!(previous.is_none(), "dashboard route already registered");
    }

    let Some((expected, sessions)) = dashboard.auth.zip(sessions) else {
        return;
    };
    let login = sessions.clone();
    routes.insert(
        (Method::POST, SESSION),
        Box::new(move |req, response| {
            let response = response.header(header::CACHE_CONTROL, "no-store");
            // A cross-origin form cannot supply Authorization or consume the attempt budget.
            let Some(credentials) = req
                .headers()
                .get(header::AUTHORIZATION)
                .and_then(|value| value.as_bytes().strip_prefix(b"Basic "))
            else {
                return Ok(response
                    .status(StatusCode::UNAUTHORIZED)
                    .body::<BytesBody>(Box::new(Full::default()))?);
            };
            let mut sessions = login.lock().unwrap();
            let now = Instant::now();
            sessions
                .failures
                .retain(|t| now.duration_since(*t) < Duration::from_secs(30));
            let response = if sessions.failures.len() >= 5 {
                response
                    .status(StatusCode::TOO_MANY_REQUESTS)
                    .header(header::RETRY_AFTER, 30)
            } else if blake3::hash(credentials) == expected.verifier {
                sessions.failures.clear();
                sessions.tokens.retain(|_, session| session.valid());
                let token = HEXLOWER.encode(&rand::random::<[u8; 32]>());
                sessions.tokens.insert(
                    blake3::hash(token.as_bytes()),
                    Session {
                        expires: Some((now + LIFETIME, SystemTime::now() + LIFETIME)),
                        logout: CancellationToken::new(),
                    },
                );
                response
                    .status(StatusCode::NO_CONTENT)
                    .header(header::SET_COOKIE, cookie(&token, LIFETIME.as_secs()))
            } else {
                sessions.failures.push(now);
                response.status(StatusCode::UNAUTHORIZED)
            };
            Ok(response.body::<BytesBody>(Box::new(Full::default()))?)
        }),
    );
    routes.insert(
        (Method::DELETE, SESSION),
        Box::new(move |req, response| {
            if let Some(id) = session_id(req.headers())
                && let Some(session) = sessions.lock().unwrap().tokens.remove(&id)
            {
                session.logout.cancel();
            }
            Ok(response
                .status(StatusCode::NO_CONTENT)
                .header(header::CACHE_CONTROL, "no-store")
                .header(header::SET_COOKIE, cookie("", 0))
                .body::<BytesBody>(Box::new(Full::default()))?)
        }),
    );
}
