use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, ensure};
use http::{HeaderMap, HeaderName, header};
use jsonwebtoken::{
    Algorithm, DecodingKey, Validation, decode, decode_header,
    jwk::{
        AlgorithmParameters, EllipticCurve, Jwk, JwkSet, KeyAlgorithm, KeyOperations, PublicKeyUse,
    },
};
use serde::Deserialize;
use tokio::sync::Mutex;
use tokio_util::sync::CancellationToken;

use super::Session;
use crate::config::Sso;

pub(super) struct Gateway {
    settings: Sso,
    header: HeaderName,
    url: String,
    client: reqwest::Client,
    cache: Mutex<Cache>,
}

#[derive(Default)]
struct Cache {
    attempted: Option<Instant>,
    keys: Option<(Instant, JwkSet)>,
}

impl Gateway {
    pub fn new(settings: Sso, client: reqwest::Client) -> Result<Self> {
        let header = settings
            .header
            .as_deref()
            .unwrap_or("Cf-Access-Jwt-Assertion")
            .parse()?;
        let url = settings.jwks_url.clone().unwrap_or_else(|| {
            format!(
                "{}/cdn-cgi/access/certs",
                settings.issuer.trim_end_matches('/')
            )
        });
        Ok(Self {
            settings,
            header,
            url,
            client,
            cache: Mutex::default(),
        })
    }

    async fn key(&self, kid: &str) -> Result<Jwk> {
        let mut cache = self.cache.lock().await;
        if let Some((loaded, keys)) = &cache.keys
            && loaded.elapsed() < Duration::from_secs(300)
            && let Some(key) = keys.find(kid)
        {
            return Ok(key.clone());
        }
        ensure!(
            cache
                .attempted
                .is_none_or(|t| t.elapsed() >= Duration::from_secs(10)),
            "key refresh throttled"
        );
        cache.attempted = Some(Instant::now());
        let mut response = self
            .client
            .get(&self.url)
            .send()
            .await?
            .error_for_status()?;
        ensure!(response.status().is_success(), "JWKS request failed");
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await? {
            ensure!(bytes.len() + chunk.len() <= 1024 * 1024, "JWKS too large");
            bytes.extend_from_slice(&chunk);
        }
        let keys: JwkSet = serde_json::from_slice(&bytes)?;
        let key = keys.find(kid).cloned();
        cache.keys = Some((Instant::now(), keys));
        key.context("unknown signing key")
    }

    pub async fn verify(&self, headers: &HeaderMap) -> Result<(blake3::Hash, Session)> {
        let mut values = headers.get_all(&self.header).iter();
        let value = values.next().context("missing assertion")?.to_str()?;
        ensure!(values.next().is_none(), "duplicate assertion");
        let token = if self.header == header::AUTHORIZATION {
            value
                .strip_prefix("Bearer ")
                .context("expected Bearer assertion")?
        } else {
            value
        };
        let header = decode_header(token)?;
        ensure!(
            matches!(header.alg, Algorithm::RS256 | Algorithm::ES256),
            "unsupported signature"
        );
        let kid = header
            .kid
            .filter(|id| !id.is_empty())
            .context("missing signing key")?;
        let key = self.key(&kid).await?;
        let (owner, expiry) = claims(&self.settings, token, header.alg, &key, SystemTime::now())?;
        let end = Instant::now()
            .checked_add(expiry.duration_since(SystemTime::now())?)
            .context("invalid expiry")?;
        Ok((
            owner,
            Session {
                expires: Some((end, expiry)),
                logout: CancellationToken::new(),
            },
        ))
    }
}

fn claims(
    settings: &Sso,
    token: &str,
    alg: Algorithm,
    key: &Jwk,
    now: SystemTime,
) -> Result<(blake3::Hash, SystemTime)> {
    #[derive(Deserialize)]
    struct Identity {
        iss: String,
        sub: String,
        exp: u64,
        nbf: Option<u64>,
    }

    let expected = match (&key.algorithm, alg) {
        (AlgorithmParameters::RSA(_), Algorithm::RS256) => KeyAlgorithm::RS256,
        (AlgorithmParameters::EllipticCurve(ec), Algorithm::ES256)
            if ec.curve == EllipticCurve::P256 =>
        {
            KeyAlgorithm::ES256
        }
        _ => anyhow::bail!("wrong key type"),
    };
    ensure!(
        key.common.key_algorithm.is_none_or(|a| a == expected)
            && key
                .common
                .public_key_use
                .as_ref()
                .is_none_or(|u| *u == PublicKeyUse::Signature)
            && key
                .common
                .key_operations
                .as_ref()
                .is_none_or(|ops| ops.contains(&KeyOperations::Verify)),
        "not a signing key"
    );
    let mut policy = Validation::new(alg);
    policy.set_required_spec_claims(&["iss", "sub", "aud", "exp"]);
    policy.set_issuer(&[&settings.issuer]);
    policy.set_audience(&[&settings.audience]);
    policy.leeway = 0;
    policy.validate_nbf = true;
    let identity = decode::<Identity>(token, &DecodingKey::from_jwk(key)?, &policy)?.claims;
    let seconds = now.duration_since(UNIX_EPOCH)?.as_secs();
    ensure!(
        !identity.sub.trim().is_empty()
            && identity.exp > seconds
            && identity.nbf.is_none_or(|t| t <= seconds),
        "invalid identity"
    );
    let realm = serde_json::to_vec(&("sso", identity.iss, &settings.audience, identity.sub))?;
    let expiry = UNIX_EPOCH
        .checked_add(Duration::from_secs(identity.exp))
        .context("invalid expiry")?;
    Ok((
        blake3::derive_key("herdrd dashboard operator v1", &realm).into(),
        expiry,
    ))
}

#[test]
fn signed_subjects_are_bound_to_the_configured_gateway() -> Result<()> {
    use crate::config::{DashboardAuth, parse};
    use jsonwebtoken::{EncodingKey, Header, encode};
    use serde_json::json;
    let cfg =
        parse(b"dashboard:\n  auth:\n    sso: {issuer: 'https://id.example', audience: 'ops'}")?;
    let DashboardAuth::Sso(sso) = cfg.dashboard.unwrap().auth else {
        panic!("expected SSO")
    };
    let key = EncodingKey::from_ec_der(
        &rcgen::KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256)?.serialize_der(),
    );
    let public = Jwk::from_encoding_key(&key, Algorithm::ES256)?;
    let now = SystemTime::now();
    let t = now.duration_since(UNIX_EPOCH)?.as_secs();
    let check = |subject: &str, audience: &str, expiry: u64| -> Result<_> {
        let token = encode(
            &Header::new(Algorithm::ES256),
            &json!({
                "iss":"https://id.example","aud":[audience],"sub":subject,"exp":expiry
            }),
            &key,
        )?;
        claims(&sso, &token, Algorithm::ES256, &public, now)
    };
    assert_ne!(check("a", "ops", t + 60)?.0, check("b", "ops", t + 60)?.0);
    assert!(check("a", "ops", t).is_err());
    assert!(check("a", "other", t + 60).is_err());
    assert!(parse(b"dashboard: {auth: {username: a, password: b, sso: {issuer: 'https://id.example', audience: ops}}}").is_err());
    assert!(parse(b"mcp: {}").is_err());
    assert!(parse(b"mcp: {auth: false}").is_ok());
    Ok(())
}
