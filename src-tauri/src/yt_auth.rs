use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha1::{Digest, Sha1};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tauri::webview::PageLoadEvent;
use tauri::{AppHandle, Emitter, Manager, WebviewUrl, WebviewWindowBuilder};
use url::Url;

use crate::storage::{delete_secret, read_secret_json, write_secret_json};

const DESKTOP_USER_AGENT: &str = if cfg!(target_os = "macos") {
    "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36"
} else if cfg!(target_os = "linux") {
    "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36"
} else {
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36"
};

const MUSIC_ORIGIN: &str = "https://music.youtube.com";
const WEB_REMIX_VERSION: &str = "1.20251006.03.00";
const MAX_LOGINS: usize = 10;
const ACCOUNTS_TTL_MS: i64 = 10 * 60_000;
const SIGNING_COOKIES: &[&str] = &["SAPISID", "__Secure-3PAPISID", "__Secure-1PAPISID"];

const SIGN_IN_URL: &str =
    "https://accounts.google.com/ServiceLogin?service=youtube&continue=https%3A%2F%2Fmusic.youtube.com%2F";

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct YtPrefs {
    #[serde(default = "default_true")]
    connected: bool,
    #[serde(default)]
    selected_channel_id: Option<String>,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StoredCookies {
    cookies: HashMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct YtChannel {
    pub id: String,
    pub name: String,
    pub handle: Option<String>,
    pub avatar_url: Option<String>,
    pub brand: bool,
    #[serde(skip_serializing)]
    auth_user: String,
    #[serde(skip_serializing)]
    page_id: Option<String>,
    #[serde(skip_serializing)]
    selected_on_web: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct YtAccount {
    pub auth_user: String,
    pub name: String,
    pub email: Option<String>,
    pub avatar_url: Option<String>,
    pub channels: Vec<YtChannel>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct YtAuthState {
    pub browser_signed_in: bool,
    pub connected: bool,
    pub signed_in: bool,
    pub accounts: Vec<YtAccount>,
    pub active: Option<YtChannelActive>,
    pub problem: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct YtChannelActive {
    pub id: String,
    pub name: String,
    pub handle: Option<String>,
    pub avatar_url: Option<String>,
    pub brand: bool,
    pub auth_user: String,
}

#[derive(Debug, Clone)]
pub struct YtError {
    pub code: &'static str,
    pub message: String,
}

impl YtError {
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

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub struct YtService {
    http: reqwest::Client,
    inner: Arc<Mutex<YtInner>>,
}

struct YtInner {
    cookies: HashMap<String, String>,
    prefs: YtPrefs,
    cached_accounts: Option<(i64, Vec<YtAccount>, Option<String>, Option<String>)>,
}

impl YtService {
    pub fn new() -> Self {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(60))
            .build()
            .expect("yt reqwest client");
        let cookies = read_secret_json::<StoredCookies>("yt-cookies")
            .map(|c| c.cookies)
            .unwrap_or_default();
        let prefs = read_secret_json::<YtPrefs>("yt-prefs").unwrap_or_default();
        Self {
            http,
            inner: Arc::new(Mutex::new(YtInner {
                cookies,
                prefs,
                cached_accounts: None,
            })),
        }
    }

    fn signing_secret(&self) -> Option<String> {
        let cookies = &self.inner.lock().cookies;
        for name in SIGNING_COOKIES {
            if let Some(val) = cookies.get(*name) {
                if !val.is_empty() {
                    return Some(val.clone());
                }
            }
        }
        None
    }

    fn cookie_header(&self) -> String {
        let cookies = &self.inner.lock().cookies;
        cookies
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join("; ")
    }

    pub fn set_cookies(&self, new_cookies: HashMap<String, String>) {
        let mut guard = self.inner.lock();
        guard.cookies = new_cookies.clone();
        guard.prefs.connected = true;
        guard.cached_accounts = None;
        let _ = write_secret_json("yt-cookies", &StoredCookies { cookies: new_cookies });
        let _ = write_secret_json("yt-prefs", &guard.prefs);
    }

    pub fn sign_out(&self) {
        let mut guard = self.inner.lock();
        guard.cookies.clear();
        guard.prefs = YtPrefs::default();
        guard.cached_accounts = None;
        delete_secret("yt-cookies");
        delete_secret("yt-prefs");
    }

    pub async fn auth_state(&self, refresh: bool) -> YtAuthState {
        let has_secret = self.signing_secret().is_some();
        let prefs = self.inner.lock().prefs.clone();
        if !has_secret {
            return YtAuthState {
                browser_signed_in: false,
                connected: prefs.connected,
                signed_in: false,
                accounts: vec![],
                active: None,
                problem: None,
            };
        }
        if !prefs.connected {
            return YtAuthState {
                browser_signed_in: true,
                connected: false,
                signed_in: false,
                accounts: vec![],
                active: None,
                problem: None,
            };
        }

        let (accounts, default_session_idx, problem) = self.load_accounts(refresh).await;
        let chosen = self.pick_active(&accounts, prefs.selected_channel_id.as_deref(), default_session_idx.as_deref());

        YtAuthState {
            browser_signed_in: true,
            connected: true,
            signed_in: chosen.is_some(),
            accounts,
            active: chosen.map(|c| YtChannelActive {
                id: c.id,
                name: c.name,
                handle: c.handle,
                avatar_url: c.avatar_url,
                brand: c.brand,
                auth_user: c.auth_user,
            }),
            problem,
        }
    }

    pub async fn select_channel(&self, channel_id: &str) -> YtAuthState {
        {
            let mut guard = self.inner.lock();
            guard.prefs.selected_channel_id = Some(channel_id.to_string());
            let _ = write_secret_json("yt-prefs", &guard.prefs);
        }
        self.auth_state(false).await
    }

    pub async fn set_connected(&self, connected: bool) -> YtAuthState {
        {
            let mut guard = self.inner.lock();
            guard.prefs.connected = connected;
            let _ = write_secret_json("yt-prefs", &guard.prefs);
        }
        self.auth_state(false).await
    }

    fn pick_active(
        &self,
        accounts: &[YtAccount],
        selected_id: Option<&str>,
        default_auth_user: Option<&str>,
    ) -> Option<YtChannel> {
        let all_channels: Vec<&YtChannel> = accounts.iter().flat_map(|a| a.channels.iter()).collect();
        if all_channels.is_empty() {
            return None;
        }
        if let Some(id) = selected_id {
            if let Some(found) = all_channels.iter().find(|c| c.id == id) {
                return Some((*found).clone());
            }
        }
        if let Some(auth_user) = default_auth_user {
            if let Some(acct) = accounts.iter().find(|a| a.auth_user == auth_user) {
                if let Some(ch) = acct.channels.iter().find(|c| c.selected_on_web).or_else(|| acct.channels.first()) {
                    return Some(ch.clone());
                }
            }
        }
        all_channels
            .iter()
            .find(|c| c.selected_on_web)
            .or_else(|| all_channels.first())
            .map(|c| (*c).clone())
    }

    async fn load_accounts(&self, refresh: bool) -> (Vec<YtAccount>, Option<String>, Option<String>) {
        if !refresh {
            let guard = self.inner.lock();
            if let Some((at, accts, def_idx, prob)) = &guard.cached_accounts {
                if now_ms() - *at < ACCOUNTS_TTL_MS {
                    return (accts.clone(), def_idx.clone(), prob.clone());
                }
            }
        }

        let default_idx = self.fetch_session_index().await;
        let mut accounts = Vec::new();
        let mut last_error: Option<String> = None;

        for idx in 0..MAX_LOGINS {
            let auth_user = idx.to_string();
            match self.music_api("account/account_menu", &auth_user, None).await {
                Ok(menu) => {
                    if let Some(acct) = self.parse_account(&auth_user, &menu).await {
                        accounts.push(acct);
                    }
                }
                Err(err) => {
                    if idx == 0 && !err.contains("403") {
                        last_error = Some(err);
                    }
                }
            }
        }

        let problem = if accounts.is_empty() {
            last_error.or_else(|| Some("Couldn't read YouTube Music account".to_string()))
        } else {
            None
        };

        self.inner.lock().cached_accounts = Some((now_ms(), accounts.clone(), default_idx.clone(), problem.clone()));
        (accounts, default_idx, problem)
    }

    async fn fetch_session_index(&self) -> Option<String> {
        let cookie_hdr = self.cookie_header();
        if cookie_hdr.is_empty() {
            return None;
        }
        let resp = self
            .http
            .get(format!("{MUSIC_ORIGIN}/"))
            .header("Cookie", cookie_hdr)
            .header("User-Agent", DESKTOP_USER_AGENT)
            .send()
            .await
            .ok()?;
        let html = resp.text().await.ok()?;
        let marker = "\"SESSION_INDEX\":\"";
        let pos = html.find(marker)?;
        let rest = &html[pos + marker.len()..];
        let end = rest.find('"')?;
        Some(rest[..end].to_string())
    }

    async fn parse_account(&self, auth_user: &str, menu: &Value) -> Option<YtAccount> {
        let header = find_first_object(menu, "activeAccountHeaderRenderer")?;
        let name = extract_text(header.get("accountName")?)?;
        let email = header.get("email").and_then(extract_text);
        let avatar_url = header
            .get("accountPhoto")
            .and_then(|p| p.get("thumbnails"))
            .and_then(|t| t.as_array())
            .and_then(|arr| arr.last())
            .and_then(|last| last.get("url"))
            .and_then(|u| u.as_str())
            .map(|s| s.to_string());

        let mut channels = Vec::new();
        if let Ok(list) = self.music_api("account/accounts_list", auth_user, None).await {
            for item in collect_objects(&list, "accountItem") {
                let Some(ch_name) = item.get("accountName").and_then(extract_text) else {
                    continue;
                };
                if ch_name.is_empty() {
                    continue;
                }
                let page_id = find_first_string(&item, "pageId");
                let handle = item
                    .get("channelHandle")
                    .and_then(extract_text)
                    .or_else(|| item.get("accountByline").and_then(extract_text));
                let ch_avatar = item
                    .get("accountPhoto")
                    .and_then(|p| p.get("thumbnails"))
                    .and_then(|t| t.as_array())
                    .and_then(|arr| arr.last())
                    .and_then(|last| last.get("url"))
                    .and_then(|u| u.as_str())
                    .map(|s| s.to_string());
                let selected = item.get("isSelected").and_then(|v| v.as_bool()).unwrap_or(false);
                let brand = page_id.is_some();
                channels.push(YtChannel {
                    id: format!("{auth_user}:{}", page_id.as_deref().unwrap_or("own")),
                    name: ch_name,
                    handle,
                    avatar_url: ch_avatar,
                    brand,
                    auth_user: auth_user.to_string(),
                    page_id,
                    selected_on_web: selected,
                });
            }
        }

        if channels.is_empty() {
            channels.push(YtChannel {
                id: format!("{auth_user}:own"),
                name: name.clone(),
                handle: email.clone(),
                avatar_url: avatar_url.clone(),
                brand: false,
                auth_user: auth_user.to_string(),
                page_id: None,
                selected_on_web: true,
            });
        }

        Some(YtAccount {
            auth_user: auth_user.to_string(),
            name,
            email,
            avatar_url,
            channels,
        })
    }

    async fn music_api(&self, endpoint: &str, auth_user: &str, page_id: Option<&str>) -> Result<Value, String> {
        let url = format!("{MUSIC_ORIGIN}/youtubei/v1/{endpoint}?prettyPrint=false");
        let body = json!({
            "context": {
                "client": {
                    "clientName": "WEB_REMIX",
                    "clientVersion": WEB_REMIX_VERSION,
                    "hl": "en",
                    "gl": "US"
                },
                "user": {}
            }
        });
        let resp = self
            .signed_request(&url, "POST", None, Some(body.to_string()), auth_user, page_id, None)
            .await
            .map_err(|e| e.message)?;
        let status = resp.status().as_u16();
        if status >= 400 {
            return Err(format!("HTTP {status}"));
        }
        resp.json::<Value>().await.map_err(|e| e.to_string())
    }

    async fn signed_request(
        &self,
        raw_url: &str,
        method: &str,
        extra_headers: Option<&serde_json::Map<String, Value>>,
        body: Option<String>,
        auth_user: &str,
        page_id: Option<&str>,
        sign_as: Option<&str>,
    ) -> Result<reqwest::Response, YtError> {
        let secret = self
            .signing_secret()
            .ok_or_else(|| YtError::new("unauthenticated", "Not signed in to YouTube Music."))?;
        let parsed = Url::parse(raw_url).map_err(|_| YtError::new("internal", "Invalid URL"))?;
        let origin = sign_as
            .map(|s| s.to_string())
            .unwrap_or_else(|| format!("{}://{}", parsed.scheme(), parsed.host_str().unwrap_or("music.youtube.com")));

        let ts = now_secs();
        let mut hasher = Sha1::new();
        hasher.update(format!("{ts} {secret} {origin}").as_bytes());
        let sig_hex = hex::encode(hasher.finalize());
        let auth_hdr = format!("SAPISIDHASH {ts}_{sig_hex}");

        let m = match method.to_ascii_uppercase().as_str() {
            "POST" => reqwest::Method::POST,
            "HEAD" => reqwest::Method::HEAD,
            _ => reqwest::Method::GET,
        };

        let ua = if cfg!(target_os = "linux") {
            "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36"
        } else {
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36"
        };
        let mut req = self
            .http
            .request(m, parsed)
            .header("Cookie", self.cookie_header())
            .header("Authorization", auth_hdr)
            .header("X-Goog-AuthUser", auth_user)
            .header("X-Origin", &origin)
            .header("Origin", &origin)
            .header("Referer", format!("{origin}/"))
            .header("User-Agent", DESKTOP_USER_AGENT);

        if let Some(pid) = page_id {
            req = req.header("X-Goog-PageId", pid);
        }

        if let Some(hdrs) = extra_headers {
            for (k, v) in hdrs {
                if let Some(vs) = v.as_str() {
                    let lower = k.to_ascii_lowercase();
                    if !matches!(
                        lower.as_str(),
                        "authorization" | "cookie" | "x-goog-authuser" | "x-goog-pageid" | "x-origin" | "origin" | "referer"
                    ) {
                        req = req.header(k.as_str(), vs);
                    }
                }
            }
        }

        if let Some(b) = body {
            req = req.header("Content-Type", "application/json").body(b);
        }

        req.send()
            .await
            .map_err(|e| YtError::new("network", format!("YouTube request failed: {e}")))
    }

    pub async fn yt_fetch(&self, params: Value) -> Result<Value, YtError> {
        let raw_url = params
            .get("url")
            .and_then(|v| v.as_str())
            .ok_or_else(|| YtError::new("internal", "Missing url"))?;
        let method = params.get("method").and_then(|v| v.as_str()).unwrap_or("GET");
        let wants_auth = params.get("auth").and_then(|v| v.as_bool()).unwrap_or(false);
        let extra_headers = params.get("headers").and_then(|v| v.as_object());
        let body_encoding = params.get("bodyEncoding").and_then(|v| v.as_str()).unwrap_or("text");
        let body_bytes = params.get("body").and_then(|v| v.as_str()).map(|s| {
            if body_encoding == "base64" {
                STANDARD.decode(s).unwrap_or_else(|_| s.as_bytes().to_vec())
            } else {
                s.as_bytes().to_vec()
            }
        });

        let parsed = Url::parse(raw_url).map_err(|_| YtError::new("forbidden", "Malformed YouTube URL"))?;
        let host = parsed.host_str().unwrap_or("");
        let path = parsed.path();

        if !wants_auth {
            let is_googlevideo = host == "googlevideo.com" || host.ends_with(".googlevideo.com");
            let is_yt = matches!(host, "music.youtube.com" | "www.youtube.com" | "youtube.com");
            let allowed_yt_path = path == "/"
                || path.starts_with("/youtubei/")
                || path.starts_with("/api/jnn/")
                || path.starts_with("/sw.js")
                || path.starts_with("/s/player/")
                || path == "/iframe_api";
            if !is_googlevideo && !(is_yt && allowed_yt_path) {
                return Err(YtError::new("forbidden", format!("yt.fetch doesn't serve {host}{path}")));
            }
            let m = if method.eq_ignore_ascii_case("POST") {
                reqwest::Method::POST
            } else if method.eq_ignore_ascii_case("HEAD") {
                reqwest::Method::HEAD
            } else {
                reqwest::Method::GET
            };
            let is_visionos = is_googlevideo && raw_url.contains("c=VISIONOS");
            let is_jnn = is_yt && path.starts_with("/api/jnn/");
            let mut req = self.http.request(m, parsed.clone());
            if is_googlevideo && !is_visionos {
                req = req
                    .header("Origin", "https://www.youtube.com")
                    .header("Referer", "https://www.youtube.com/");
            } else if is_yt && !is_jnn {
                let yt_origin = if host == "www.youtube.com" {
                    "https://www.youtube.com"
                } else {
                    MUSIC_ORIGIN
                };
                req = req
                    .header("Origin", yt_origin)
                    .header("Referer", format!("{yt_origin}/"));
            }
            let mut has_ct = false;
            if let Some(hdrs) = extra_headers {
                for (k, v) in hdrs {
                    let lower = k.to_ascii_lowercase();
                    if matches!(lower.as_str(), "origin" | "referer" | "host") {
                        continue;
                    }
                    if lower == "content-type" {
                        has_ct = true;
                    }
                    if let Some(vs) = v.as_str() {
                        req = req.header(k.as_str(), vs);
                    }
                }
            }
            if let Some(bytes) = body_bytes {
                if !has_ct {
                    req = req.header(
                        "Content-Type",
                        if is_googlevideo { "application/x-protobuf" } else { "application/json" },
                    );
                }
                req = req.body(bytes);
            }
            let resp = req
                .send()
                .await
                .map_err(|e| YtError::new("network", format!("YouTube fetch failed: {e}")))?;
            return serialize_response(resp).await;
        }

        let body = body_bytes.map(|b| String::from_utf8_lossy(&b).into_owned());

        let is_stats = matches!(host, "s.youtube.com" | "music.youtube.com" | "www.youtube.com")
            && (path.starts_with("/api/stats/playback")
                || path.starts_with("/api/stats/watchtime")
                || path.starts_with("/api/stats/atr"))
            && method.eq_ignore_ascii_case("GET");
        let is_innertube =
            matches!(host, "music.youtube.com" | "www.youtube.com") && path.starts_with("/youtubei/v1/");

        if !is_stats && !is_innertube {
            return Err(YtError::new("forbidden", format!("yt.fetch doesn't serve {host}{path}")));
        }

        let state = self.auth_state(false).await;
        let active = state
            .active
            .ok_or_else(|| YtError::new("unauthenticated", "Not signed in to YouTube Music."))?;
        let page_id = self
            .inner
            .lock()
            .cached_accounts
            .as_ref()
            .and_then(|(_, accts, _, _)| {
                accts
                    .iter()
                    .flat_map(|a| a.channels.iter())
                    .find(|c| c.id == active.id)
                    .and_then(|c| c.page_id.clone())
            });

        let resp = self
            .signed_request(
                raw_url,
                method,
                extra_headers,
                body,
                &active.auth_user,
                page_id.as_deref(),
                if is_stats { Some(MUSIC_ORIGIN) } else { None },
            )
            .await?;

        serialize_response(resp).await
    }

    pub fn is_signed_in(&self) -> bool {
        self.signing_secret().is_some()
    }

    pub fn open_sign_in(
        self: &Arc<Self>,
        app: &AppHandle,
        add_account: bool,
        login_hint: Option<String>,
    ) -> Result<(), String> {
        if let Some(existing) = app.get_webview_window("yt-signin") {
            let _ = existing.set_focus();
            return Ok(());
        }
        let target_url = if add_account {
            SIGN_IN_URL.replace("ServiceLogin", "AddSession")
        } else {
            SIGN_IN_URL.to_string()
        };
        let mut parsed: Url = target_url.parse().map_err(|e| format!("{e}"))?;
        if let Some(hint) = login_hint.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            parsed.query_pairs_mut().append_pair("Email", hint).append_pair("login_hint", hint);
        }
        let yt_nav = Arc::clone(self);
        let app_nav = app.clone();
        let yt_load = Arc::clone(self);
        let app_load = app.clone();

        let ua = if cfg!(target_os = "linux") {
            "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36"
        } else {
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36"
        };
        let win = WebviewWindowBuilder::new(app, "yt-signin", WebviewUrl::External(parsed))
            .title("Sign in with Google · BitChord")
            .inner_size(520.0, 760.0)
            .resizable(true)
            .transparent(false)
            .decorations(true)
            .visible(true)
            .user_agent(DESKTOP_USER_AGENT)
            .on_navigation(move |nav_url| {
                let host = nav_url.host_str().unwrap_or("");
                if matches!(host, "music.youtube.com" | "www.youtube.com") {
                    let yt_clone = Arc::clone(&yt_nav);
                    let app_clone = app_nav.clone();
                    tauri::async_runtime::spawn(async move {
                        tokio::time::sleep(Duration::from_millis(650)).await;
                        try_capture_signin_cookies(app_clone, yt_clone).await;
                    });
                }
                true
            })
            .on_page_load(move |_, payload| {
                if matches!(payload.event(), PageLoadEvent::Finished) {
                    let host = payload.url().host_str().unwrap_or("");
                    if matches!(host, "music.youtube.com" | "www.youtube.com") {
                        let yt_clone = Arc::clone(&yt_load);
                        let app_clone = app_load.clone();
                        tauri::async_runtime::spawn(async move {
                            try_capture_signin_cookies(app_clone, yt_clone).await;
                        });
                    }
                }
            })
            .build()
            .map_err(|e| format!("Failed opening sign-in window: {e}"))?;

        let _ = win.set_focus();
        Ok(())
    }
}

async fn try_capture_signin_cookies(app_clone: AppHandle, yt_clone: Arc<YtService>) {
    let Some(w) = app_clone.get_webview_window("yt-signin") else {
        return;
    };
    let Ok(cookies) = w.cookies_for_url(Url::parse(MUSIC_ORIGIN).unwrap()) else {
        return;
    };
    let mut map = HashMap::new();
    for c in cookies {
        map.insert(c.name().to_string(), c.value().to_string());
    }
    if !SIGNING_COOKIES.iter().any(|k| map.contains_key(*k)) {
        return;
    }
    yt_clone.set_cookies(map);
    let _ = w.close();
    let state = yt_clone.auth_state(true).await;
    let linked_email = state.accounts.first().and_then(|a| a.email.clone());
    let linked_name = state
        .accounts
        .first()
        .map(|a| a.name.clone())
        .filter(|n| !n.is_empty());
    if linked_email.is_some() {
        let app_state = app_clone.state::<crate::AppState>();
        app_state
            .stats_sync
            .set_linked_google_account(&app_clone, linked_email, linked_name);
        if app_state.stats_sync.should_auto_connect_drive() {
            let app_for_drive = app_clone.clone();
            tauri::async_runtime::spawn(async move {
                let _ = app_for_drive
                    .state::<crate::AppState>()
                    .stats_sync
                    .connect_drive_oauth(&app_for_drive)
                    .await;
            });
        }
    }
    let _ = app_clone.emit(
        "bitchord-bridge:event",
        json!({ "event": "yt.authState", "data": state }),
    );
}

async fn serialize_response(resp: reqwest::Response) -> Result<Value, YtError> {
    let status = resp.status().as_u16();
    let final_url = resp.url().to_string();
    let mut headers = serde_json::Map::new();
    let mut content_type = String::new();
    for (k, v) in resp.headers() {
        if let Ok(s) = v.to_str() {
            let lower = k.as_str().to_ascii_lowercase();
            if lower == "content-type" {
                content_type = s.to_ascii_lowercase();
            }
            headers.insert(lower, json!(s));
        }
    }
    let bytes = resp
        .bytes()
        .await
        .map_err(|e| YtError::new("network", format!("Failed reading YouTube body: {e}")))?;
    let textual = content_type.contains("json")
        || content_type.contains("text")
        || content_type.contains("javascript")
        || content_type.contains("xml");
    let (body, encoding) = if textual {
        (String::from_utf8_lossy(&bytes).into_owned(), "text")
    } else {
        (STANDARD.encode(&bytes), "base64")
    };
    Ok(json!({
        "status": status,
        "headers": headers,
        "body": body,
        "bodyEncoding": encoding,
        "url": final_url,
    }))
}

fn find_first_object(root: &Value, key: &str) -> Option<Value> {
    match root {
        Value::Array(arr) => arr.iter().find_map(|item| find_first_object(item, key)),
        Value::Object(map) => {
            if let Some(val) = map.get(key) {
                if val.is_object() {
                    return Some(val.clone());
                }
            }
            map.values().find_map(|v| find_first_object(v, key))
        }
        _ => None,
    }
}

fn collect_objects(root: &Value, key: &str) -> Vec<Value> {
    let mut out = Vec::new();
    collect_objects_rec(root, key, &mut out);
    out
}

fn collect_objects_rec(root: &Value, key: &str, out: &mut Vec<Value>) {
    match root {
        Value::Array(arr) => {
            for item in arr {
                collect_objects_rec(item, key, out);
            }
        }
        Value::Object(map) => {
            for (k, v) in map {
                if k == key && v.is_object() {
                    out.push(v.clone());
                } else {
                    collect_objects_rec(v, key, out);
                }
            }
        }
        _ => {}
    }
}

fn find_first_string(root: &Value, key: &str) -> Option<String> {
    match root {
        Value::Array(arr) => arr.iter().find_map(|item| find_first_string(item, key)),
        Value::Object(map) => {
            for (k, v) in map {
                if k == key {
                    if let Some(s) = v.as_str() {
                        if !s.is_empty() {
                            return Some(s.to_string());
                        }
                    }
                }
                if let Some(found) = find_first_string(v, key) {
                    return Some(found);
                }
            }
            None
        }
        _ => None,
    }
}

fn extract_text(node: &Value) -> Option<String> {
    if let Some(runs) = node.get("runs").and_then(|r| r.as_array()) {
        let joined: String = runs
            .iter()
            .filter_map(|r| r.get("text").and_then(|t| t.as_str()))
            .collect();
        if !joined.is_empty() {
            return Some(joined);
        }
    }
    node.get("simpleText")
        .and_then(|s| s.as_str())
        .map(|s| s.to_string())
}
