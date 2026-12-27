use std::{
    collections::HashMap,
    sync::{Arc, LazyLock, Mutex},
    time::{Duration, Instant},
};

use data_encoding::HEXLOWER;
use http::{HeaderMap, Method, StatusCode, header};
use http_body_util::Full;
use iroh_relay::server::http_server::{BytesBody, Handlers};
use static_files::Resource;

use crate::config::Dashboard;

const SESSION: &str = "/dashboard/api/session";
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
    tokens: HashMap<blake3::Hash, Instant>,
    failures: Vec<Instant>,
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

pub fn register(routes: &mut Handlers, dashboard: Dashboard) {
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

    let sessions = Arc::new(Mutex::new(Sessions::default()));
    let protected = dashboard.auth.map(|_| sessions.clone());
    let previous = routes.insert(
        (Method::GET, "/dashboard/api/hello"),
        Box::new(move |req, response| {
            let response = response.header(header::CACHE_CONTROL, "no-store");
            if let Some(sessions) = &protected {
                let sessions = sessions.lock().unwrap();
                let expiry = session_id(req.headers()).and_then(|id| sessions.tokens.get(&id));
                if expiry.is_none_or(|&end| end <= Instant::now()) {
                    return Ok(response
                        .status(StatusCode::UNAUTHORIZED)
                        .body::<BytesBody>(Box::new(Full::default()))?);
                }
            }
            let body = serde_json::json!({
                "message": "Hello, world!",
                "authenticated": protected.is_some(),
            });
            Ok(response
                .header(header::CONTENT_TYPE, "application/json")
                .body::<BytesBody>(Box::new(Full::new(body.to_string().into())))?)
        }),
    );
    assert!(previous.is_none(), "dashboard route already registered");

    let Some(expected) = dashboard.auth else {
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
            } else if blake3::hash(credentials) == expected {
                sessions.failures.clear();
                sessions.tokens.retain(|_, end| *end > now);
                let token = HEXLOWER.encode(&rand::random::<[u8; 32]>());
                sessions
                    .tokens
                    .insert(blake3::hash(token.as_bytes()), now + LIFETIME);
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
            if let Some(id) = session_id(req.headers()) {
                sessions.lock().unwrap().tokens.remove(&id);
            }
            Ok(response
                .status(StatusCode::NO_CONTENT)
                .header(header::CACHE_CONTROL, "no-store")
                .header(header::SET_COOKIE, cookie("", 0))
                .body::<BytesBody>(Box::new(Full::default()))?)
        }),
    );
}
