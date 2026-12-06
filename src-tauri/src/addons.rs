use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use p256::ecdsa::signature::Signer;
use p256::ecdsa::{Signature, SigningKey};
use p256::elliptic_curve::pkcs8::{DecodePrivateKey, EncodePrivateKey, LineEnding};
use p256::PublicKey;
use parking_lot::Mutex;
use rand_core::OsRng;
use reqwest::redirect::Policy;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use url::Url;

use crate::storage::{read_secret_json, write_secret_json};

const DEFAULT_AUTH_URL: &str = "https://bitchord-auth.kushagrasingh.in";
const TOKEN_HEADER: &str = "X-BitChord-Token";
const PROOF_HEADER: &str = "X-BitChord-Proof";
const PROOF_CONTEXT: &str = "bitchord-addon-proof/v1";
const DESKTOP_CONTEXT: &str = "bitchord-desktop-attest/v1";

const REFRESH_BEFORE_MS: i64 = 5 * 60_000;
const PROOF_REUSE_MS: i64 = 30_000;
const REFUSED_BACKOFF_MS: i64 = 15 * 60_000;
const TRANSIENT_BACKOFF_MS: i64 = 30_000;
const MAX_REDIRECTS: usize = 3;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StoredAddonAuth {
    token: String,
    expires_at: i64,
    pkcs8_pem: String,
    #[serde(default)]
    clock_offset_ms: i64,
}

#[derive(Clone)]
struct Session {
    token: String,
    expires_at_ms: i64,
    signing_key: SigningKey,
    token_hash: String,
}

#[derive(Clone)]
struct Refusal {
    message: String,
    until_ms: i64,
    transient: bool,
}

#[derive(Debug, Clone)]
pub struct AddonError {
    pub code: &'static str,
    pub message: String,
}

impl AddonError {
    fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn normalize_host(host: &str) -> String {
    host.trim()
        .to_ascii_lowercase()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .trim_end_matches('.')
        .to_string()
}

fn user_agent() -> String {
    format!("BitChord/v{}", env!("CARGO_PKG_VERSION"))
}

pub struct AddonService {
    http: reqwest::Client,
    state: Arc<Mutex<AuthInner>>,
    attest_lock: Arc<tokio::sync::Mutex<()>>,
}

struct AuthInner {
    session: Option<Session>,
    refusal: Option<Refusal>,
    clock_offset_ms: i64,
    proofs: HashMap<String, (i64, String)>,
}

impl AddonService {
    pub fn new() -> Self {
        let http = reqwest::Client::builder()
            .redirect(Policy::none())
            .timeout(Duration::from_secs(45))
            .build()
            .expect("addon reqwest client");

        let mut inner = AuthInner {
            session: None,
            refusal: None,
            clock_offset_ms: 0,
            proofs: HashMap::new(),
        };

        if let Some(saved) = read_secret_json::<StoredAddonAuth>("addon-auth") {
            inner.clock_offset_ms = saved.clock_offset_ms;
            if saved.expires_at > now_ms() {
                if let Ok(key) = SigningKey::from_pkcs8_pem(&saved.pkcs8_pem) {
                    let hash = URL_SAFE_NO_PAD.encode(Sha256::digest(saved.token.as_bytes()));
                    inner.session = Some(Session {
                        token: saved.token,
                        expires_at_ms: saved.expires_at,
                        signing_key: key,
                        token_hash: hash,
                    });
                }
            }
        }

        Self {
            http,
            state: Arc::new(Mutex::new(inner)),
            attest_lock: Arc::new(tokio::sync::Mutex::new(())),
        }
    }

    pub fn load_sources(&self) -> Value {
        let sources = read_secret_json::<Vec<Value>>("addon-sources");
        json!({ "sources": sources })
    }

    pub fn save_sources(&self, sources: Vec<Value>) -> Result<Value, AddonError> {
        write_secret_json("addon-sources", &sources)
            .map_err(|e| AddonError::new("internal", format!("Failed to save addon sources: {e}")))?;
        Ok(json!({}))
    }

    pub async fn check_auth(&self, raw_url: &str) -> Result<Value, AddonError> {
        let url = Url::parse(raw_url).map_err(|_| AddonError::new("unauthenticated", "Invalid addon URL"))?;
        let _ = self.auth_headers(&url, None).await?;
        let guard = self.state.lock();
        let valid = guard
            .session
            .as_ref()
            .filter(|s| s.expires_at_ms - REFRESH_BEFORE_MS > now_ms());
        let problem = guard
            .refusal
            .as_ref()
            .filter(|r| r.until_ms > now_ms())
            .map(|r| r.message.clone());
        Ok(json!({
            "verified": valid.is_some(),
            "expiresAt": valid.map(|s| s.expires_at_ms),
            "problem": problem,
        }))
    }

    pub async fn fetch(&self, params: Value) -> Result<Value, AddonError> {
        let raw_url = params
            .get("url")
            .and_then(|v| v.as_str())
            .ok_or_else(|| AddonError::new("internal", "Missing addon url"))?;
        let wants_auth = params.get("auth").and_then(|v| v.as_bool()).unwrap_or(false);

        let mut current_url = Url::parse(raw_url).map_err(|_| AddonError::new("internal", "Invalid addon URL"))?;
        let mut auth_allowed = true;
        let mut auth_active = wants_auth;
        let mut rejected_token: Option<String> = None;
        let mut auth_retries = 0;
        let mut redirects = 0;

        loop {
            let auth_headers = if auth_active && auth_allowed {
                self.auth_headers(&current_url, rejected_token.as_deref()).await?
            } else {
                HashMap::new()
            };

            let mut req = self
                .http
                .get(current_url.clone())
                .header("Accept", "application/json")
                .header("User-Agent", user_agent());

            if let Some(hdrs) = params.get("headers").and_then(|v| v.as_object()) {
                for (k, v) in hdrs {
                    if let Some(vs) = v.as_str() {
                        let lower = k.to_ascii_lowercase();
                        if lower != "cookie" && lower != "origin" && lower != "x-bitchord-token" && lower != "x-bitchord-proof" {
                            req = req.header(k.as_str(), vs);
                        }
                    }
                }
            }
            for (k, v) in &auth_headers {
                req = req.header(k.as_str(), v.as_str());
            }

            let resp = req
                .send()
                .await
                .map_err(|e| AddonError::new("network", format!("Addon request failed: {e}")))?;

            let status = resp.status().as_u16();
            if (300..400).contains(&status) {
                redirects += 1;
                if redirects > MAX_REDIRECTS {
                    return Err(AddonError::new("network", "Addon redirected too many times"));
                }
                let loc = resp
                    .headers()
                    .get("location")
                    .and_then(|v| v.to_str().ok())
                    .ok_or_else(|| AddonError::new("network", "Addon redirect without a usable Location"))?;
                let next_url = current_url
                    .join(loc)
                    .map_err(|_| AddonError::new("network", "Malformed redirect Location"))?;
                let same_origin = current_url.scheme().eq_ignore_ascii_case(next_url.scheme())
                    && current_url.host_str().map(|h| h.to_ascii_lowercase())
                        == next_url.host_str().map(|h| h.to_ascii_lowercase())
                    && current_url.port_or_known_default() == next_url.port_or_known_default();
                auth_allowed = auth_allowed && same_origin;
                current_url = next_url;
                continue;
            }

            if status == 401 {
                if let Some(challenge) = resp
                    .headers()
                    .get("www-authenticate")
                    .and_then(|v| v.to_str().ok())
                {
                    if challenge.trim_start().to_ascii_lowercase().starts_with("bitchord") {
                        if !auth_allowed {
                            return Err(AddonError::new(
                                "unauthenticated",
                                "Addon redirected to another host and asked for credentials",
                            ));
                        }
                        let code = extract_auth_error(challenge);
                        if auth_retries >= 2 {
                            return Err(AddonError::new("unauthenticated", rejection_message(code.as_deref())));
                        }
                        if auth_headers.is_empty() {
                            auth_active = true;
                        } else if matches!(code.as_deref(), Some("expired") | Some("invalid_token")) {
                            rejected_token = auth_headers.get(TOKEN_HEADER).cloned();
                        } else {
                            return Err(AddonError::new("unauthenticated", rejection_message(code.as_deref())));
                        }
                        auth_retries += 1;
                        continue;
                    }
                }
            }

            let mut out_headers = serde_json::Map::new();
            for (k, v) in resp.headers() {
                if let Ok(s) = v.to_str() {
                    out_headers.insert(k.as_str().to_ascii_lowercase(), json!(s));
                }
            }
            let final_url = resp.url().to_string();
            let body = resp
                .text()
                .await
                .map_err(|e| AddonError::new("network", format!("Failed reading addon response: {e}")))?;

            return Ok(json!({
                "status": status,
                "headers": out_headers,
                "body": body,
                "bodyEncoding": "text",
                "url": final_url,
                "authed": auth_active,
            }));
        }
    }

    async fn auth_headers(&self, url: &Url, rejected_token: Option<&str>) -> Result<HashMap<String, String>, AddonError> {
        let host = url.host_str().unwrap_or("");
        let loopback = matches!(host, "localhost" | "127.0.0.1" | "::1" | "[::1]");
        if url.scheme() != "https" && !loopback {
            return Err(AddonError::new(
                "unauthenticated",
                "This addon asks for BitChord verification but isn't using HTTPS",
            ));
        }
        let s = self.current_session(rejected_token).await?;
        let normalized = normalize_host(host);
        let proof = self.proof(&s, &normalized);
        let mut map = HashMap::new();
        map.insert(TOKEN_HEADER.to_string(), s.token);
        map.insert(PROOF_HEADER.to_string(), proof);
        Ok(map)
    }

    async fn current_session(&self, rejected_token: Option<&str>) -> Result<Session, AddonError> {
        if let Some(s) = self.usable_session(rejected_token) {
            return Ok(s);
        }

        let _guard = self.attest_lock.lock().await;
        if let Some(s) = self.usable_session(rejected_token) {
            return Ok(s);
        }
        if let Some(refusal) = self.standing_refusal() {
            let code = if refusal.transient { "network" } else { "unauthenticated" };
            return Err(AddonError::new(code, refusal.message));
        }

        match self.attest().await {
            Ok((session, clock_offset)) => {
                let pem = session
                    .signing_key
                    .to_pkcs8_pem(LineEnding::LF)
                    .map(|p| p.to_string())
                    .unwrap_or_default();
                {
                    let mut inner = self.state.lock();
                    inner.refusal = None;
                    inner.clock_offset_ms = clock_offset;
                    inner.proofs.clear();
                    inner.session = Some(session.clone());
                }
                let _ = write_secret_json(
                    "addon-auth",
                    &StoredAddonAuth {
                        token: session.token.clone(),
                        expires_at: session.expires_at_ms,
                        pkcs8_pem: pem,
                        clock_offset_ms: clock_offset,
                    },
                );
                Ok(session)
            }
            Err((backoff_ms, transient, msg)) => {
                let refusal = Refusal {
                    message: msg.clone(),
                    until_ms: now_ms() + backoff_ms,
                    transient,
                };
                self.state.lock().refusal = Some(refusal);
                let code = if transient { "network" } else { "unauthenticated" };
                Err(AddonError::new(code, msg))
            }
        }
    }

    fn usable_session(&self, rejected_token: Option<&str>) -> Option<Session> {
        let inner = self.state.lock();
        inner.session.as_ref().and_then(|s| {
            if Some(s.token.as_str()) != rejected_token && s.expires_at_ms - REFRESH_BEFORE_MS > now_ms() {
                Some(s.clone())
            } else {
                None
            }
        })
    }

    fn standing_refusal(&self) -> Option<Refusal> {
        let inner = self.state.lock();
        inner.refusal.as_ref().and_then(|r| {
            if r.until_ms > now_ms() {
                Some(r.clone())
            } else {
                None
            }
        })
    }

    async fn attest(&self) -> Result<(Session, i64), (i64, bool, String)> {
        let auth_base = std::env::var("BITCHORD_ADDON_AUTH_URL")
            .unwrap_or_else(|_| DEFAULT_AUTH_URL.to_string())
            .trim_end_matches('/')
            .to_string();

        let started = now_ms();
        let challenge_resp = self
            .http
            .get(format!("{auth_base}/v1/challenge"))
            .header("Accept", "application/json")
            .timeout(Duration::from_secs(20))
            .send()
            .await
            .map_err(|_| (TRANSIENT_BACKOFF_MS, true, "Couldn't reach BitChord's addon verification service".to_string()))?;

        if !challenge_resp.status().is_success() {
            return Err(classify_auth_error(challenge_resp.status().as_u16(), challenge_resp.text().await.unwrap_or_default()));
        }

        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Challenge {
            challenge: String,
            server_time: i64,
        }
        let ch: Challenge = challenge_resp
            .json()
            .await
            .map_err(|_| (TRANSIENT_BACKOFF_MS, true, "Invalid response from addon auth service".to_string()))?;
        let clock_offset = ch.server_time - (started + now_ms()) / 2;

        let signing_key = SigningKey::random(&mut OsRng);
        let public_key = PublicKey::from(signing_key.verifying_key());
        let jwk_str = public_key.to_jwk_string();
        let jwk_val: Value = serde_json::from_str(&jwk_str).unwrap_or_else(|_| json!({}));

        let msg = format!("{DESKTOP_CONTEXT}\n{}", ch.challenge);
        let sig: Signature = signing_key.sign(msg.as_bytes());
        let sig_b64 = URL_SAFE_NO_PAD.encode(sig.to_bytes());

        let platform = if cfg!(target_os = "linux") {
            "linux"
        } else if cfg!(target_os = "macos") {
            "darwin"
        } else {
            "win32"
        };
        let body = json!({
            "challenge": ch.challenge,
            "publicKey": {
                "kty": jwk_val.get("kty"),
                "crv": jwk_val.get("crv"),
                "x": jwk_val.get("x"),
                "y": jwk_val.get("y"),
            },
            "signature": sig_b64,
            "platform": platform,
            "version": env!("CARGO_PKG_VERSION"),
        });

        let attest_resp = self
            .http
            .post(format!("{auth_base}/v1/attest-desktop"))
            .header("Accept", "application/json")
            .json(&body)
            .timeout(Duration::from_secs(20))
            .send()
            .await
            .map_err(|_| (TRANSIENT_BACKOFF_MS, true, "Couldn't reach BitChord's addon verification service".to_string()))?;

        if !attest_resp.status().is_success() {
            let status = attest_resp.status().as_u16();
            let text = attest_resp.text().await.unwrap_or_default();
            return Err(classify_auth_error(status, text));
        }

        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct AttestAnswer {
            token: String,
            expires_at: i64,
        }
        let ans: AttestAnswer = attest_resp
            .json()
            .await
            .map_err(|_| (TRANSIENT_BACKOFF_MS, true, "Invalid attestation answer".to_string()))?;
        let token_hash = URL_SAFE_NO_PAD.encode(Sha256::digest(ans.token.as_bytes()));
        Ok((
            Session {
                token: ans.token,
                expires_at_ms: ans.expires_at,
                signing_key,
                token_hash,
            },
            clock_offset,
        ))
    }

    fn proof(&self, session: &Session, host: &str) -> String {
        let cache_key = format!("{host}|{}", session.token_hash);
        let now = now_ms();
        let mut inner = self.state.lock();
        if let Some((made_at, cached)) = inner.proofs.get(&cache_key) {
            if now - *made_at < PROOF_REUSE_MS {
                return cached.clone();
            }
        }
        let timestamp = now + inner.clock_offset_ms;
        let message = format!("{PROOF_CONTEXT}\n{host}\n{timestamp}\n{}", session.token_hash);
        let sig: Signature = session.signing_key.sign(message.as_bytes());
        let header = format!("v1.{timestamp}.{}", URL_SAFE_NO_PAD.encode(sig.to_bytes()));
        if inner.proofs.len() > 64 {
            inner.proofs.clear();
        }
        inner.proofs.insert(cache_key, (now, header.clone()));
        header
    }
}

fn classify_auth_error(status: u16, text: String) -> (i64, bool, String) {
    if status == 429 || status >= 500 {
        return (
            TRANSIENT_BACKOFF_MS,
            true,
            format!("Couldn't reach BitChord's addon verification service (HTTP {status})"),
        );
    }
    if status == 404 {
        return (
            REFUSED_BACKOFF_MS,
            false,
            "BitChord's addon verification service doesn't support desktop attestation".to_string(),
        );
    }
    let parsed: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    let err_code = parsed.get("error").and_then(|v| v.as_str()).unwrap_or("");
    let err_msg = parsed
        .get("message")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .unwrap_or_else(|| format!("HTTP {status}"));
    let backoff = if err_code == "outdated_app" {
        TRANSIENT_BACKOFF_MS
    } else {
        REFUSED_BACKOFF_MS
    };
    (backoff, false, format!("BitChord couldn't verify this PC: {err_msg}"))
}

fn extract_auth_error(challenge: &str) -> Option<String> {
    let idx = challenge.find("error=\"")?;
    let rest = &challenge[idx + 7..];
    let end = rest.find('"')?;
    Some(rest[..end].to_string())
}

fn rejection_message(code: Option<&str>) -> String {
    match code {
        Some("stale_proof") => "This addon rejected the request because this computer's clock is wrong".to_string(),
        Some("unavailable") => "This addon couldn't check BitChord's verification right now".to_string(),
        Some(other) => format!("This addon didn't accept BitChord's verification ({other})"),
        None => "This addon didn't accept BitChord's verification".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_www_authenticate_error_code() {
        let header = r#"BitChord realm="addon", error="expired", error_description="old token""#;
        assert_eq!(extract_auth_error(header).as_deref(), Some("expired"));
        assert_eq!(extract_auth_error("Bearer realm=\"x\""), None);
    }

    #[test]
    fn formats_rejection_messages_clearly() {
        assert!(rejection_message(Some("stale_proof")).contains("clock"));
        assert!(rejection_message(Some("bad_sig")).contains("bad_sig"));
    }

    #[test]
    fn classifies_404_desktop_attestation_unavailability() {
        let (backoff, transient, msg) = classify_auth_error(404, String::new());
        assert_eq!(backoff, REFUSED_BACKOFF_MS);
        assert!(!transient);
        assert!(msg.contains("desktop attestation"));
    }
}
