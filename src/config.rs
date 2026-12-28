#[cfg(unix)]
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::{
    env,
    fs::{self, File, OpenOptions},
    io::{ErrorKind, Write},
    net::SocketAddr,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail, ensure};
use data_encoding::BASE64;
use iroh::{RelayUrl, SecretKey};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, pem::PemObject};
use serde::Deserialize;

use crate::roster::Policy;

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    pub daemon: Option<Selector>,
    pub dashboard: Option<Dashboard>,
    pub mcp: Option<Mcp>,
    pub server: Server,
    pub peer: Peer,
    pub ca_cert: Option<PathBuf>,
    pub relays: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Dashboard {
    #[serde(deserialize_with = "dashboard_auth")]
    pub auth: DashboardAuth,
    pub origin: Option<String>,
}

pub enum DashboardAuth {
    Open,
    Password {
        verifier: blake3::Hash,
        operator: blake3::Hash,
    },
    Sso(Sso),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sso {
    pub issuer: String,
    pub audience: String,
    pub header: Option<String>,
    pub jwks_url: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Mcp {
    pub http_bind: Option<SocketAddr>,
    #[serde(deserialize_with = "mcp_auth")]
    pub auth: Option<blake3::Hash>,
}

fn mcp_auth<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<blake3::Hash>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged, deny_unknown_fields)]
    enum Auth {
        Flag(bool),
        Bearer { token: String },
    }
    match Auth::deserialize(deserializer)? {
        Auth::Flag(false) => Ok(None),
        Auth::Bearer { token } if valid_bearer(&token) => Ok(Some(blake3::hash(token.as_bytes()))),
        _ => Err(serde::de::Error::custom("invalid mcp.auth")),
    }
}

fn dashboard_auth<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<DashboardAuth, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged, deny_unknown_fields)]
    enum Auth {
        Flag(bool),
        Credentials { username: String, password: String },
        Gateway { sso: Sso },
    }

    match Auth::deserialize(deserializer)? {
        Auth::Flag(false) => Ok(DashboardAuth::Open),
        Auth::Gateway { sso } => Ok(DashboardAuth::Sso(sso)),
        Auth::Credentials { username, password }
            if !username.trim().is_empty()
                && !username.contains(':')
                && !password.trim().is_empty() =>
        {
            let encoded = BASE64.encode(format!("{username}:{password}").as_bytes());
            Ok(DashboardAuth::Password {
                verifier: blake3::hash(encoded.as_bytes()),
                operator: blake3::hash(username.as_bytes()),
            })
        }
        _ => Err(serde::de::Error::custom("invalid dashboard.auth")),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Selector {
    pub mode: Option<String>,
    pub name: Option<String>,
}

#[derive(Default, Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Enrollment {
    #[default]
    Shared,
    Invite,
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Server {
    pub bind: Option<SocketAddr>,
    pub public_url: Option<String>,
    pub secret_file: Option<PathBuf>,
    pub enrollment: Enrollment,
    pub policy: Option<Policy>,
    pub cluster_dir: Option<PathBuf>,
    tls_cert: Option<PathBuf>,
    tls_key: Option<PathBuf>,
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Peer {
    pub url: Option<String>,
    pub secret_file: Option<PathBuf>,
    pub invite_file: Option<PathBuf>,
}

pub struct Mesh {
    pub origins: Vec<RelayUrl>,
    pub secret: String,
}

fn home(var: &str, default: &str) -> Result<PathBuf> {
    let base = match env::var_os(var).filter(|v| !v.is_empty()) {
        Some(path) => PathBuf::from(path),
        #[cfg(unix)]
        None => env::home_dir()
            .context("missing home directory")?
            .join(default),
        #[cfg(windows)]
        None => PathBuf::from(env::var_os(default).with_context(|| format!("missing {default}"))?),
    };
    Ok(base.join("herdrd"))
}

pub fn path() -> Result<PathBuf> {
    let default = if cfg!(windows) { "APPDATA" } else { ".config" };
    Ok(home("XDG_CONFIG_HOME", default)?.join("config.yaml"))
}

pub fn parse(bytes: &[u8]) -> Result<Settings> {
    let yaml = std::str::from_utf8(bytes).context("config.yaml must be UTF-8")?;
    // Parser diagnostics may contain the offending line, including credentials.
    let mut cfg: Settings = serde_saphyr::from_str(yaml)
        .map_err(|_| anyhow::anyhow!("invalid YAML settings in config.yaml"))?;
    if let Some(dashboard) = &mut cfg.dashboard {
        if let Some(origin) = dashboard.origin.take() {
            dashboard.origin = Some(
                origins(Some(origin), vec![])?[0]
                    .as_str()
                    .trim_end_matches('/')
                    .into(),
            );
        }
        if let DashboardAuth::Sso(sso) = &dashboard.auth {
            ensure!(!sso.audience.trim().is_empty(), "missing SSO audience");
            if let Some(header) = &sso.header {
                http::HeaderName::from_bytes(header.as_bytes()).context("invalid SSO header")?;
            }
            for url in std::iter::once(&sso.issuer).chain(&sso.jwks_url) {
                let url = reqwest::Url::parse(url).context("invalid SSO URL")?;
                ensure!(
                    url.scheme() == "https"
                        && url.username().is_empty()
                        && url.password().is_none()
                        && url.fragment().is_none()
                        && url.query().is_none(),
                    "expected HTTPS SSO URL without credentials"
                );
            }
        }
    }
    Ok(cfg)
}

pub fn load() -> Result<Settings> {
    let path = path()?;
    match fs::read(&path) {
        Ok(bytes) => parse(&bytes).with_context(|| path.display().to_string()),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(Settings::default()),
        Err(e) => Err(e).with_context(|| path.display().to_string()),
    }
}

pub fn origins(primary: Option<String>, relays: Vec<String>) -> Result<Vec<RelayUrl>> {
    let mut origins = Vec::new();
    for value in std::iter::once(primary.context("missing server URL")?).chain(relays) {
        let url: RelayUrl = value.parse().context("invalid HTTPS origin")?;
        ensure!(
            url.scheme() == "https"
                && url.path() == "/"
                && url.username().is_empty()
                && url.password().is_none()
                && url.query().is_none()
                && url.fragment().is_none()
                && !matches!(url.host_str(), None | Some("0.0.0.0" | "[::]" | "*")),
            "expected a non-wildcard HTTPS origin without credentials"
        );
        if !origins.contains(&url) {
            origins.push(url);
        }
    }
    Ok(origins)
}

pub fn valid_bearer(value: &str) -> bool {
    !value.is_empty() && value.bytes().all(|c| c.is_ascii_graphic())
}

pub fn credential(value: Option<String>, file: Option<&Path>) -> Result<String> {
    let secret = match value {
        Some(secret) => secret,
        None => fs::read_to_string(file.context("missing credential or credential file")?)
            .context("reading credential")?
            .trim_end_matches(['\r', '\n'])
            .to_owned(),
    };
    ensure!(
        valid_bearer(&secret),
        "expected a nonempty bearer token without spaces"
    );
    Ok(secret)
}

pub fn digest(token: &str) -> String {
    blake3::hash(token.as_bytes()).to_hex().to_string()
}

impl Mesh {
    pub fn primary(&self) -> &RelayUrl {
        &self.origins[0]
    }

    pub fn device(origins: Vec<RelayUrl>, key: &SecretKey, name: &str) -> Self {
        let mut scope: Vec<_> = origins.iter().map(|url| url.as_str()).collect();
        scope.sort_unstable();
        let context = format!("herdrd device v1\n{name}\n{}", scope.join("\n"));
        let secret = blake3::keyed_hash(&key.to_bytes(), context.as_bytes())
            .to_hex()
            .to_string();
        Self { origins, secret }
    }

    pub fn marker(&self) -> String {
        digest(&self.secret)
    }
}

pub fn certificates(path: &Path) -> Result<Vec<CertificateDer<'static>>> {
    let chain = CertificateDer::pem_file_iter(path)?.collect::<Result<Vec<_>, _>>()?;
    ensure!(!chain.is_empty(), "empty certificate file");
    Ok(chain)
}

impl Server {
    pub fn tls(&self) -> Result<rustls::ServerConfig> {
        let chain = certificates(self.tls_cert.as_deref().context("missing tls_cert")?)?;
        let key =
            PrivateKeyDer::from_pem_file(self.tls_key.as_deref().context("missing tls_key")?)?;
        Ok(
            rustls::ServerConfig::builder_with_provider(iroh_relay::tls::default_provider())
                .with_safe_default_protocol_versions()?
                .with_no_client_auth()
                .with_single_cert(chain, key)?,
        )
    }
}

pub fn state() -> Result<PathBuf> {
    home(
        "XDG_STATE_HOME",
        if cfg!(windows) {
            "LOCALAPPDATA"
        } else {
            ".local/state"
        },
    )
}

pub fn session_dir() -> Result<PathBuf> {
    let session = env::var("HC_SESSION").unwrap_or_default();
    let name = session.trim();
    ensure!(
        !matches!(name, "." | "..")
            && !name.contains('/')
            && !(cfg!(windows) && name.contains(['\\', ':'])),
        "invalid HC_SESSION"
    );
    Ok(state()?
        .join("sessions")
        .join(if name.is_empty() { "default" } else { name }))
}

#[cfg(unix)]
pub fn private_dir(path: &Path) -> Result<()> {
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(path)?;
    fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
    Ok(())
}

#[cfg(windows)]
pub use crate::windows::private_dir;

pub fn private_file() -> OpenOptions {
    let mut options = File::options();
    options.write(true);
    #[cfg(unix)]
    options.mode(0o600);
    options
}

pub fn existing_key() -> Result<Option<SecretKey>> {
    match fs::read(state()?.join("identity")) {
        Ok(bytes) => Ok(Some(SecretKey::from_bytes(
            &bytes.try_into().ok().context("invalid identity")?,
        ))),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => bail!("reading identity: {e}"),
    }
}

pub fn identity() -> Result<(SecretKey, File)> {
    let dir = state()?;
    private_dir(&dir)?;
    #[cfg(unix)]
    let lock = File::open(&dir)?;
    #[cfg(windows)]
    let lock = private_file()
        .read(true)
        .create(true)
        .truncate(false)
        .open(dir.join("identity.lock"))?;
    lock.try_lock().context("herdrd is already running")?;
    let key = match existing_key()? {
        Some(key) => key,
        None => {
            let key = SecretKey::generate();
            let mut file = private_file().create_new(true).open(dir.join("identity"))?;
            file.write_all(&key.to_bytes())?;
            file.sync_all()?;
            key
        }
    };
    Ok((key, lock))
}
