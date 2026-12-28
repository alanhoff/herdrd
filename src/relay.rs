use std::{fmt, net::SocketAddr, sync::Arc, time::Duration};

use anyhow::{Context, Result, bail, ensure};
use data_encoding::HEXLOWER;
use http::{HeaderMap, Method, StatusCode, header::AUTHORIZATION};
use http_body_util::Full;
use hyper::{
    body::Incoming,
    service::{Service, service_fn},
};
use hyper_util::rt::{TokioIo, TokioTimer};
use iroh::{
    Endpoint, EndpointAddr, EndpointId, RelayConfig, RelayMode, RelayProtocolVersion, RelayUrl,
    SecretKey,
    endpoint::{QuicTransportConfig, presets::Minimal},
    tls::CaTlsConfig,
};
use iroh_relay::{
    RelayQuicConfig,
    server::{
        Access, AccessControl, ClientRequest, QuicConfig, RelayUrls, Server, ServerConfig,
        http_server::{BytesBody, Handlers, HyperResult, RelayService, RelayServiceWithNotify},
        streams::MaybeTlsStream,
    },
};
use rustls::pki_types::CertificateDer;
use tokio::{net::TcpListener, sync::Notify, task::JoinSet, time::timeout};
use tokio_rustls::TlsAcceptor;
use tokio_util::sync::CancellationToken;

use crate::{
    access::{self, Authority},
    config::{Enrollment, Mesh, valid_bearer},
};

const HOME: &str = "x-herdrd-relay";
const ID: &str = "x-herdrd-id";
const NAME: &str = "x-herdrd-name";
const DIGEST: &str = "x-herdrd-digest";
const PROOF: &str = "x-herdrd-proof";

struct Gate {
    mesh: Arc<Mesh>,
    authority: Arc<Authority>,
}

impl fmt::Debug for Gate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Gate")
    }
}

fn bearer(headers: &HeaderMap) -> Option<&str> {
    headers
        .get(AUTHORIZATION)?
        .to_str()
        .ok()?
        .strip_prefix("Bearer ")
        .filter(|token| valid_bearer(token))
}

#[test]
fn missing_and_empty_bearers_are_not_tokens() {
    let mut headers = HeaderMap::new();
    assert!(bearer(&headers).is_none());
    headers.insert(AUTHORIZATION, http::HeaderValue::from_static("Bearer "));
    assert!(bearer(&headers).is_none());
}

impl AccessControl for Gate {
    async fn on_connect(&self, request: &ClientRequest) -> Access {
        let allowed = bearer(request.headers()).is_some_and(|token| {
            token
                == self
                    .authority
                    .relay_token(&self.mesh.secret, request.endpoint_id())
                || (self.authority.mode == Enrollment::Invite
                    && self
                        .authority
                        .book()
                        .authorized(request.endpoint_id(), None, token))
        });
        if allowed {
            Access::Allow
        } else {
            Access::Deny { reason: None }
        }
    }
}

fn redeem(authority: &Authority, headers: &HeaderMap) -> Result<()> {
    let token = bearer(headers).context("missing invitation")?;
    let field = |name: &str| {
        headers
            .get(name)
            .and_then(|h| h.to_str().ok())
            .context("missing enrollment field")
    };
    let id: EndpointId = field(ID)?.parse()?;
    ensure!(id.to_string() == field(ID)?, "invalid device id");
    // Iroh HTTP handlers are synchronous. Yield this runtime worker before disk I/O.
    tokio::task::block_in_place(|| {
        authority.enroll(token, id, field(NAME)?, field(DIGEST)?, field(PROOF)?)
    })
}

fn handlers(endpoint: Endpoint, gate: Arc<Gate>) -> Handlers {
    let mut handlers = Handlers::default();
    handlers.insert(
        (Method::GET, "/ping"),
        Box::new(|_, response| Ok(response.body::<BytesBody>(Box::new(Full::default()))?)),
    );
    let authority = gate.authority.clone();
    handlers.insert(
        (Method::POST, "/enroll"),
        Box::new(move |req, response| {
            let status = if !authority.active() {
                503
            } else if redeem(&authority, req.headers()).is_ok() {
                204
            } else {
                403
            };
            Ok(response
                .status(status)
                .body::<BytesBody>(Box::new(Full::default()))?)
        }),
    );
    handlers.insert(
        (Method::GET, "/bootstrap"),
        Box::new(move |req, response| {
            let status = match (gate.authority.active(), bearer(req.headers())) {
                (false, _) => 503,
                (true, Some(token)) if gate.authority.mode == Enrollment::Invite => {
                    match gate.authority.book().by_token(token) {
                        Some(device) if device.revoked => 403,
                        Some(_) => 200,
                        None => 401,
                    }
                }
                (true, Some(token)) if token == gate.mesh.secret => 200,
                _ => 401,
            };
            if status != 200 {
                return Ok(response
                    .status(status)
                    .body::<BytesBody>(Box::new(Full::default()))?);
            }
            let addr = endpoint.addr();
            let home = addr.relay_urls().next().unwrap_or(gate.mesh.primary());
            Ok(response
                .header("Cache-Control", "no-store")
                .header(HOME, home.as_str())
                .body::<BytesBody>(Box::new(Full::new(endpoint.id().to_string().into())))?)
        }),
    );
    handlers
}

type Reply = futures_util::future::BoxFuture<'static, HyperResult<http::Response<BytesBody>>>;

pub async fn serve(
    bind: SocketAddr,
    tls: rustls::ServerConfig,
    web: impl Fn(http::Request<Incoming>) -> Reply + Clone + Sync + Send + 'static,
    mesh: Arc<Mesh>,
    authority: Arc<Authority>,
    endpoint: Endpoint,
    stop: CancellationToken,
) -> Result<()> {
    let listener = TcpListener::bind(bind).await?;
    let mut quic = QuicConfig::new(bind);
    quic.server_config = Some(tls.clone());
    let mut config = ServerConfig::default();
    config.quic = Some(quic);
    let mut qad = Server::spawn(config).await?;
    let tls = TlsAcceptor::from(Arc::new(tls));
    let mut books = authority.subscribe();
    let gate = Arc::new(Gate { mesh, authority });
    let service = RelayService::builder()
        .relay_urls(RelayUrls::new([gate.mesh.primary().clone()])?)
        .min_protocol_version(RelayProtocolVersion::V3)
        .handlers(handlers(endpoint, gate.clone()))
        .access(gate)
        .build()?;

    let mut clients = JoinSet::new();
    let mut sweep = tokio::time::interval(Duration::from_secs(1));
    loop {
        tokio::select! {
            _ = stop.cancelled() => break,
            result = qad.join() => {
                result??;
                bail!("QUIC address discovery stopped")
            }
            Some(done) = clients.join_next() => done?,
            _ = async {
                tokio::select! { _ = books.changed() => (), _ = sweep.tick() => () }
            } => {
                for id in books.borrow_and_update().revoked() {
                    service.clients().disconnect(id, None);
                }
            }
            accepted = listener.accept() => {
                let (stream, _) = accepted?;
                let tls = tls.clone();
                let web = web.clone();
                let limit = Duration::from_secs(10);
                let relay = RelayServiceWithNotify::with_timeout(service.clone(), Arc::new(Notify::new()), limit);
                clients.spawn(async move {
                    let Ok(Ok(stream)) = timeout(limit, tls.accept(stream)).await else { return };
                    // Iroh downcasts the upgraded stream to this exact type.
                    let io = TokioIo::new(MaybeTlsStream::Tls(stream));
                    let http = service_fn(move |req: http::Request<Incoming>| {
                        let path = req.uri().path();
                        let reply = if matches!(path, "/mcp" | "/dashboard") || path.starts_with("/dashboard/") {
                            web(req)
                        } else {
                            Box::pin(relay.call(req))
                        };
                        async move { reply.await.map_err(std::io::Error::other) }
                    });
                    let _ = hyper::server::conn::http1::Builder::new()
                        .timer(TokioTimer::new())
                        .header_read_timeout(limit)
                        .serve_connection(io, http).with_upgrades().await;
                });
            }
        }
    }
    clients.shutdown().await;
    service.shutdown().await;
    qad.shutdown().await?;
    Ok(())
}

pub async fn endpoint(
    key: SecretKey,
    mesh: &Mesh,
    server: Option<&Authority>,
    ca: Vec<CertificateDer<'static>>,
    alpns: Vec<Vec<u8>>,
) -> Result<Endpoint> {
    let token = match server {
        Some(auth) => auth.relay_token(&mesh.secret, key.public()),
        None => mesh.secret.clone(),
    };
    let relays = mesh
        .origins
        .iter()
        .map(|url| {
            let qad = RelayQuicConfig::new(url.port_or_known_default().unwrap());
            RelayConfig::new(url.clone(), Some(qad)).with_auth_token(token.clone())
        })
        .collect();
    let transport = QuicTransportConfig::builder()
        .max_idle_timeout(Some(Duration::from_secs(12).try_into()?))
        .build();
    Ok(Endpoint::builder(Minimal)
        .secret_key(key)
        .alpns(alpns)
        .transport_config(transport)
        .ca_tls_config(CaTlsConfig::embedded().with_extra_roots(ca))
        .relay_mode(RelayMode::Custom(relays))
        .min_relay_protocol_version(RelayProtocolVersion::V3)
        .bind()
        .await?)
}

pub(crate) fn client(endpoint: &Endpoint) -> Result<reqwest::Client> {
    Ok(reqwest::Client::builder()
        .tls_backend_preconfigured(endpoint.tls_config().clone())
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(5))
        .build()?)
}

pub enum Bootstrap {
    Ready(EndpointAddr),
    Unauthorized,
    Revoked,
}

pub async fn bootstrap(endpoint: &Endpoint, mesh: &Mesh, origin: &RelayUrl) -> Result<Bootstrap> {
    let response = client(endpoint)?
        .get(origin.join("bootstrap")?)
        .bearer_auth(&mesh.secret)
        .send()
        .await?;
    match response.status() {
        StatusCode::UNAUTHORIZED => return Ok(Bootstrap::Unauthorized),
        StatusCode::FORBIDDEN => return Ok(Bootstrap::Revoked),
        StatusCode::OK => (),
        status => bail!("bootstrap: {status}"),
    }
    let home: RelayUrl = response
        .headers()
        .get(HOME)
        .context("missing home relay")?
        .to_str()?
        .parse()?;
    ensure!(mesh.origins.contains(&home), "untrusted control relay");
    let body = response.text().await?;
    let id: EndpointId = body.parse()?;
    ensure!(id.to_string() == body, "expected full hex control ID");
    Ok(Bootstrap::Ready(EndpointAddr::new(id).with_relay_url(home)))
}

pub async fn enroll(
    endpoint: &Endpoint,
    mesh: &Mesh,
    key: &SecretKey,
    name: &str,
    token: &str,
) -> Result<()> {
    let digest = mesh.marker();
    let proof = key.sign(access::claim(token, name, &digest).as_bytes());
    let client = client(endpoint)?;
    // After a lost response an already-authorized device can bootstrap without replaying its claim.
    for origin in mesh.origins.iter().cycle() {
        match bootstrap(endpoint, mesh, origin).await {
            Ok(Bootstrap::Ready(_)) => return Ok(()),
            Ok(Bootstrap::Revoked) => bail!("device revoked"),
            Ok(Bootstrap::Unauthorized) => {
                let response = client
                    .post(origin.join("enroll")?)
                    .bearer_auth(token)
                    .header(ID, key.public().to_string())
                    .header(NAME, name)
                    .header(DIGEST, &digest)
                    .header(PROOF, HEXLOWER.encode(&proof.to_bytes()))
                    .send()
                    .await;
                if let Ok(response) = response {
                    match response.status() {
                        StatusCode::NO_CONTENT => return Ok(()),
                        StatusCode::SERVICE_UNAVAILABLE => (),
                        status => bail!("enrollment rejected: {status}"),
                    }
                }
            }
            Err(e) => log::info!("enrollment: {e}"),
        }
        tokio::time::sleep(Duration::from_millis(300)).await;
    }
    unreachable!()
}
