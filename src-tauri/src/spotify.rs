use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha1::{Digest, Sha1};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter, Manager, WebviewUrl, WebviewWindowBuilder};
use url::Url;

use crate::storage::{delete_secret, read_secret_json, write_secret_json};

const WEB_PLAYER: &str = "https://open.spotify.com";
const CDN: &str = "https://open.spotifycdn.com/cdn/build/web-player/";
const PATHFINDER: &str = "https://api-partner.spotify.com/pathfinder/v2/query";
const CLIENT_TOKEN_URL: &str = "https://clienttoken.spotify.com/v1/clienttoken";
const LIKED_ID: &str = "liked";
const LIKED_COVER: &str = "https://misc.scdn.co/liked-songs/liked-songs-640.png";
const SIGN_IN_URL: &str = "https://accounts.spotify.com/login?continue=https%3A%2F%2Fopen.spotify.com%2F";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SpotifyStored {
    sp_dc: String,
    #[serde(default = "default_true")]
    connected: bool,
    #[serde(default)]
    device_id: Option<String>,
}

fn default_true() -> bool {
    true
}

#[derive(Clone)]
struct WebPlayerMeta {
    client_version: String,
    secret_version: u32,
    secret_codes: Vec<u8>,
    hashes: std::collections::HashMap<String, String>,
    fetched_at_ms: i64,
}

#[derive(Clone)]
struct AccessToken {
    token: String,
    expires_at_ms: i64,
    client_id: Option<String>,
    sp_dc: String,
}

#[derive(Debug, Clone)]
pub struct SpotifyError {
    pub code: &'static str,
    pub message: String,
}

impl SpotifyError {
    fn new(code: &'static str, msg: impl Into<String>) -> Self {
        Self {
            code,
            message: msg.into(),
        }
    }
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn known_hashes() -> std::collections::HashMap<String, String> {
    [
        ("libraryV3", "390c78e5b951029bad359785e69b07b536a509c581cbcd0aded5e5067f187455"),
        ("fetchPlaylist", "21ea11a6ac75a5f3e01fd365d29c18e0a4a8b7dc09f89bbb5d73910190c6acaf"),
        ("fetchLibraryTracks", "087278b20b743578a6262c2b0b4bcd20d879c503cc359a2285baf083ef944240"),
        ("canvas", "575138ab27cd5c1b3e54da54d0a7cc8d85485402de26340c2145f0f6bb5e7a9f"),
        ("searchTracks", "b02683192a98dde7966b5e6655a79eeb62713eab703eda9902c932818dd52751"),
        ("profileAttributes", "08ffb4730af3746e04a8301396f20875dbbce10c75243803091a9274eacc8ac0"),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_string(), v.to_string()))
    .collect()
}

pub struct SpotifyService {
    http: reqwest::Client,
    inner: Arc<Mutex<SpotifyInner>>,
}

struct SpotifyInner {
    stored: Option<SpotifyStored>,
    device_id: String,
    access: Option<AccessToken>,
    client_token: Option<(String, i64)>,
    web_player: Option<WebPlayerMeta>,
    profile: Option<Value>,
    retry_after_ms: i64,
}

impl SpotifyService {
    pub fn new() -> Self {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(30))
            .build()
            .expect("spotify reqwest client");
        let stored = read_secret_json::<SpotifyStored>("spotify");
        let device_id = stored
            .as_ref()
            .and_then(|s| s.device_id.clone())
            .unwrap_or_else(|| uuid::Uuid::new_v4().to_string().replace('-', ""));
        Self {
            http,
            inner: Arc::new(Mutex::new(SpotifyInner {
                stored,
                device_id,
                access: None,
                client_token: None,
                web_player: None,
                profile: None,
                retry_after_ms: 0,
            })),
        }
    }

    pub fn set_cookie(&self, sp_dc: String) {
        let mut inner = self.inner.lock();
        let dev = inner.device_id.clone();
        let stored = SpotifyStored {
            sp_dc,
            connected: true,
            device_id: Some(dev),
        };
        inner.stored = Some(stored.clone());
        inner.access = None;
        inner.client_token = None;
        inner.profile = None;
        inner.retry_after_ms = 0;
        let _ = write_secret_json("spotify", &stored);
    }

    pub async fn set_connected(&self, connected: bool) -> Value {
        {
            let mut inner = self.inner.lock();
            if let Some(ref mut s) = inner.stored {
                s.connected = connected;
                let _ = write_secret_json("spotify", s);
            } else if !connected {
                delete_secret("spotify");
            }
            inner.access = None;
            inner.client_token = None;
            inner.profile = None;
            inner.retry_after_ms = 0;
        }
        self.auth_state(false).await
    }

    pub async fn auth_state(&self, refresh: bool) -> Value {
        if refresh {
            let mut inner = self.inner.lock();
            inner.access = None;
            inner.client_token = None;
            inner.profile = None;
            inner.retry_after_ms = 0;
        }
        let (signed_in_cookie, connected) = {
            let inner = self.inner.lock();
            (
                inner.stored.as_ref().map(|s| !s.sp_dc.is_empty()).unwrap_or(false),
                inner.stored.as_ref().map(|s| s.connected).unwrap_or(true),
            )
        };
        if !signed_in_cookie || !connected {
            return json!({
                "browserSignedIn": signed_in_cookie,
                "connected": connected,
                "signedIn": false,
                "user": null,
                "problem": null,
            });
        }
        let cached_profile = self.inner.lock().profile.clone();
        if let Some(user) = cached_profile {
            return json!({
                "browserSignedIn": true,
                "connected": true,
                "signedIn": true,
                "user": user,
                "problem": null,
            });
        }
        match self.gql("profileAttributes", json!({})).await {
            Ok(root) => {
                let prof = root.pointer("/data/me/profile");
                let name = prof
                    .and_then(|p| p.get("name").or_else(|| p.get("username")))
                    .and_then(|v| v.as_str())
                    .unwrap_or("Spotify");
                let avatar = prof
                    .and_then(|p| p.pointer("/avatar/sources"))
                    .and_then(|s| s.as_array())
                    .and_then(|a| a.first())
                    .and_then(|s| s.get("url"))
                    .and_then(|u| u.as_str());
                let user = json!({ "name": name, "avatarUrl": avatar });
                self.inner.lock().profile = Some(user.clone());
                json!({
                    "browserSignedIn": true,
                    "connected": true,
                    "signedIn": true,
                    "user": user,
                    "problem": null,
                })
            }
            Err(e) => json!({
                "browserSignedIn": true,
                "connected": true,
                "signedIn": false,
                "user": null,
                "problem": e.message,
            }),
        }
    }

    pub fn open_sign_in(self: &Arc<Self>, app: &AppHandle) -> Result<(), String> {
        if let Some(existing) = app.get_webview_window("spotify-signin") {
            let _ = existing.set_focus();
            return Ok(());
        }
        let parsed: Url = SIGN_IN_URL.parse().map_err(|e| format!("{e}"))?;
        let sp = Arc::clone(self);
        let app_handle = app.clone();

        let win = WebviewWindowBuilder::new(app, "spotify-signin", WebviewUrl::External(parsed))
            .title("Sign in to Spotify · BitChord")
            .inner_size(520.0, 760.0)
            .resizable(true)
            .on_navigation(move |nav_url| {
                if nav_url.host_str() == Some("open.spotify.com") {
                    let sp_clone = Arc::clone(&sp);
                    let app_clone = app_handle.clone();
                    tauri::async_runtime::spawn(async move {
                        tokio::time::sleep(Duration::from_millis(700)).await;
                        if let Some(w) = app_clone.get_webview_window("spotify-signin") {
                            if let Ok(cookies) = w.cookies_for_url(Url::parse(WEB_PLAYER).unwrap()) {
                                if let Some(sp_dc) = cookies.into_iter().find(|c| c.name() == "sp_dc") {
                                    sp_clone.set_cookie(sp_dc.value().to_string());
                                    let _ = w.close();
                                    let state = sp_clone.auth_state(true).await;
                                    let _ = app_clone.emit(
                                        "bitchord-bridge:event",
                                        json!({ "event": "spotify.authState", "data": state }),
                                    );
                                }
                            }
                        }
                    });
                }
                true
            })
            .build()
            .map_err(|e| format!("Failed opening Spotify sign-in: {e}"))?;
        let _ = win.set_focus();
        Ok(())
    }

    async fn web_player(&self, force: bool) -> WebPlayerMeta {
        if !force {
            let guard = self.inner.lock();
            if let Some(meta) = &guard.web_player {
                if now_ms() - meta.fetched_at_ms < 12 * 3_600_000 {
                    return meta.clone();
                }
            }
        }
        let mut hashes = known_hashes();
        let mut client_version = "1.2.77.0".to_string();
        let mut secret_version = 12u32;
        let mut secret_codes: Vec<u8> = vec![
            107, 81, 49, 57, 67, 93, 87, 81, 69, 67, 40, 93, 48, 50, 46, 91, 94, 113, 41, 47,
        ];

        if let Ok(resp) = self.http.get(format!("{WEB_PLAYER}/")).send().await {
            if let Ok(html) = resp.text().await {
                if let Some(b64) = between(&html, "<script id=\"appServerConfig\" type=\"text/plain\">", "</script>") {
                    if let Ok(bytes) = STANDARD.decode(b64.trim()) {
                        if let Ok(val) = serde_json::from_slice::<Value>(&bytes) {
                            if let Some(cv) = val.get("clientVersion").and_then(|v| v.as_str()) {
                                if !cv.is_empty() {
                                    client_version = cv.to_string();
                                }
                            }
                        }
                    }
                }
                if let Some(bundle_url) = extract_bundle_url(&html) {
                    if let Ok(bresp) = self.http.get(&bundle_url).send().await {
                        if let Ok(bundle) = bresp.text().await {
                            if let Some((ver, codes)) = extract_newest_secret(&bundle) {
                                secret_version = ver;
                                secret_codes = codes;
                            }
                            for op in ["libraryV3", "fetchPlaylist", "fetchLibraryTracks", "canvas", "searchTracks", "profileAttributes"] {
                                if let Some(h) = extract_query_hash(&bundle, op) {
                                    hashes.insert(op.to_string(), h);
                                }
                            }
                            if let Some(chunk_hash) = extract_search_chunk_hash(&bundle) {
                                if let Ok(cresp) = self.http.get(format!("{CDN}xpui-routes-search.{chunk_hash}.js")).send().await {
                                    if let Ok(chunk) = cresp.text().await {
                                        if let Some(h) = extract_query_hash(&chunk, "searchTracks") {
                                            hashes.insert("searchTracks".to_string(), h);
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        let meta = WebPlayerMeta {
            client_version,
            secret_version,
            secret_codes,
            hashes,
            fetched_at_ms: now_ms(),
        };
        self.inner.lock().web_player = Some(meta.clone());
        meta
    }

    async fn access_token(&self) -> Result<AccessToken, SpotifyError> {
        let (sp_dc, connected, cached, retry_after) = {
            let inner = self.inner.lock();
            (
                inner.stored.as_ref().map(|s| s.sp_dc.clone()).unwrap_or_default(),
                inner.stored.as_ref().map(|s| s.connected).unwrap_or(false),
                inner.access.clone(),
                inner.retry_after_ms,
            )
        };
        if sp_dc.is_empty() || !connected {
            return Err(SpotifyError::new("unauthenticated", "Not signed in to Spotify"));
        }
        if let Some(tok) = cached {
            if tok.sp_dc == sp_dc && now_ms() < tok.expires_at_ms - 30_000 {
                return Ok(tok);
            }
        }
        if now_ms() < retry_after {
            return Err(SpotifyError::new("unauthenticated", "Spotify token unavailable; retrying shortly"));
        }

        for force in [false, true] {
            let player = self.web_player(force).await;
            let code = totp_sha1(&player.secret_codes, now_ms() as u64);
            let url = format!(
                "{WEB_PLAYER}/api/token?reason=init&productType=web-player&totp={code}&totpServer={code}&totpVer={}",
                player.secret_version
            );
            let resp = self
                .http
                .get(url)
                .header("Cookie", format!("sp_dc={sp_dc}"))
                .header("Origin", WEB_PLAYER)
                .header("Referer", format!("{WEB_PLAYER}/"))
                .header("App-Platform", "WebPlayer")
                .send()
                .await
                .map_err(|e| SpotifyError::new("network", format!("Spotify token request failed: {e}")))?;

            let status = resp.status().as_u16();
            let body: Value = resp.json().await.unwrap_or(Value::Null);
            if body.get("totpVerExpired").is_some() && !force {
                continue;
            }
            if status == 401 {
                return Err(SpotifyError::new("unauthenticated", "Your Spotify session has expired. Sign in again."));
            }
            if body.get("isAnonymous").and_then(|v| v.as_bool()) == Some(true) {
                return Err(SpotifyError::new("unauthenticated", "Not signed in to Spotify"));
            }
            if let Some(tok) = body.get("accessToken").and_then(|v| v.as_str()) {
                let exp = body
                    .get("accessTokenExpirationTimestampMs")
                    .and_then(|v| v.as_i64())
                    .unwrap_or_else(|| now_ms() + 3_600_000);
                let client_id = body.get("clientId").and_then(|v| v.as_str()).map(|s| s.to_string());
                let access = AccessToken {
                    token: tok.to_string(),
                    expires_at_ms: exp,
                    client_id,
                    sp_dc,
                };
                self.inner.lock().access = Some(access.clone());
                return Ok(access);
            }
        }
        self.inner.lock().retry_after_ms = now_ms() + 60_000;
        Err(SpotifyError::new("unauthenticated", "Spotify would not mint a token"))
    }

    async fn client_token(&self, bearer: &AccessToken, player: &WebPlayerMeta) -> Option<String> {
        {
            let inner = self.inner.lock();
            if let Some((tok, exp)) = &inner.client_token {
                if now_ms() < *exp - 30_000 {
                    return Some(tok.clone());
                }
            }
        }
        let cid = bearer.client_id.as_deref()?;
        let dev_id = self.inner.lock().device_id.clone();
        let body = json!({
            "client_data": {
                "client_version": player.client_version,
                "client_id": cid,
                "js_sdk_data": {
                    "device_brand": "unknown",
                    "device_model": "unknown",
                    "os": if cfg!(target_os = "macos") { "macos" } else if cfg!(target_os = "linux") { "linux" } else { "windows" },
                    "os_version": "unknown",
                    "device_id": dev_id,
                    "device_type": "computer",
                }
            }
        });
        let resp = self
            .http
            .post(CLIENT_TOKEN_URL)
            .header("Accept", "application/json")
            .header("Content-Type", "application/json")
            .json(&body)
            .send()
            .await
            .ok()?;
        let val: Value = resp.json().await.ok()?;
        if val.get("response_type").and_then(|v| v.as_str()) != Some("RESPONSE_GRANTED_TOKEN_RESPONSE") {
            return None;
        }
        let tok = val.pointer("/granted_token/token").and_then(|v| v.as_str())?.to_string();
        let expires_in = val
            .pointer("/granted_token/expires_after_seconds")
            .and_then(|v| v.as_i64())
            .unwrap_or(3600);
        self.inner.lock().client_token = Some((tok.clone(), now_ms() + expires_in * 1000));
        Some(tok)
    }

    async fn gql(&self, op: &str, variables: Value) -> Result<Value, SpotifyError> {
        for retried in [false, true] {
            let bearer = self.access_token().await?;
            let player = self.web_player(false).await;
            let ctok = self.client_token(&bearer, &player).await;
            let hash = player.hashes.get(op).cloned().unwrap_or_default();

            let mut req = self
                .http
                .post(PATHFINDER)
                .header("Authorization", format!("Bearer {}", bearer.token))
                .header("Accept", "application/json")
                .header("Content-Type", "application/json;charset=UTF-8")
                .header("App-Platform", "WebPlayer")
                .header("Origin", WEB_PLAYER)
                .header("Referer", format!("{WEB_PLAYER}/"));
            if let Some(c) = ctok {
                req = req.header("Client-Token", c);
            }
            let resp = req
                .json(&json!({
                    "variables": variables,
                    "operationName": op,
                    "extensions": { "persistedQuery": { "version": 1, "sha256Hash": hash } },
                }))
                .send()
                .await
                .map_err(|e| SpotifyError::new("network", format!("Spotify {op} failed: {e}")))?;

            let status = resp.status().as_u16();
            if status == 401 && !retried {
                let mut inner = self.inner.lock();
                inner.access = None;
                inner.client_token = None;
                continue;
            }
            let body: Value = resp
                .json()
                .await
                .map_err(|_| SpotifyError::new("internal", format!("Spotify {op} returned invalid JSON")))?;
            if !retried {
                let is_pqnf = body
                    .get("errors")
                    .and_then(|e| e.as_array())
                    .map(|arr| {
                        arr.iter().any(|e| {
                            e.get("message")
                                .and_then(|m| m.as_str())
                                .unwrap_or("")
                                .contains("PersistedQueryNotFound")
                        })
                    })
                    .unwrap_or(false);
                if is_pqnf {
                    let _ = self.web_player(true).await;
                    continue;
                }
            }
            if status >= 400 {
                return Err(SpotifyError::new("internal", format!("Spotify {op} failed ({status})")));
            }
            return Ok(body);
        }
        Err(SpotifyError::new("internal", format!("Spotify {op} failed after retry")))
    }

    pub async fn playlists(&self, offset: u64) -> Result<Value, SpotifyError> {
        let root = self
            .gql(
                "libraryV3",
                json!({
                    "filters": ["Playlists"],
                    "order": null,
                    "textFilter": "",
                    "features": ["LIKED_SONGS", "YOUR_EPISODES_V2", "PRERELEASES", "EVENTS"],
                    "limit": 50,
                    "offset": offset,
                    "flatten": true,
                    "expandedFolders": [],
                    "folderUri": null,
                    "includeFoldersWhenFlattening": false,
                }),
            )
            .await?;
        let library = root
            .pointer("/data/me/libraryV3")
            .ok_or_else(|| SpotifyError::new("internal", "Spotify library response was empty"))?;
        let raw = library.get("items").and_then(|v| v.as_array()).cloned().unwrap_or_default();
        let mut items: Vec<Value> = raw
            .iter()
            .filter_map(|entry| {
                let wrapper = entry.get("item")?;
                let typename = wrapper.get("__typename")?.as_str()?;
                if !typename.to_ascii_lowercase().contains("playlist") {
                    return None;
                }
                let data = wrapper.get("data")?;
                if data.get("__typename").and_then(|v| v.as_str()) != Some("Playlist") {
                    return None;
                }
                let uri = wrapper.get("_uri")?.as_str()?;
                let name = data.get("name")?.as_str()?.trim();
                if name.is_empty() {
                    return None;
                }
                let id = uri.split(':').last()?;
                let owner = data.pointer("/ownerV2/data/name").and_then(|v| v.as_str());
                let image_url = data
                    .pointer("/images/items/0/sources")
                    .and_then(largest_image);
                Some(json!({ "id": id, "name": name, "owner": owner, "imageUrl": image_url }))
            })
            .collect();
        if offset == 0 {
            items.insert(0, json!({ "id": LIKED_ID, "name": "Liked Songs", "owner": null, "imageUrl": LIKED_COVER }));
        }
        let total = library.get("totalCount").and_then(|v| v.as_u64()).unwrap_or(raw.len() as u64);
        Ok(json!({ "items": items, "total": total, "raw": raw.len() }))
    }

    pub async fn tracks(&self, playlist_id: &str, offset: u64) -> Result<Value, SpotifyError> {
        if playlist_id == LIKED_ID {
            let root = self
                .gql("fetchLibraryTracks", json!({ "offset": offset, "limit": 100 }))
                .await?;
            let tracks = root
                .pointer("/data/me/library/tracks")
                .ok_or_else(|| SpotifyError::new("internal", "Spotify liked songs response was empty"))?;
            let raw = tracks.get("items").and_then(|v| v.as_array()).cloned().unwrap_or_default();
            let items: Vec<Value> = raw
                .iter()
                .filter_map(|entry| {
                    let wrapper = entry.get("track")?;
                    let data = wrapper.get("data")?;
                    let uri = wrapper
                        .get("_uri")
                        .or_else(|| data.get("uri"))
                        .and_then(|v| v.as_str())?;
                    parse_track(data, uri)
                })
                .collect();
            let total = tracks.get("totalCount").and_then(|v| v.as_u64()).unwrap_or(raw.len() as u64);
            return Ok(json!({ "items": items, "total": total, "raw": raw.len() }));
        }

        let root = self
            .gql(
                "fetchPlaylist",
                json!({
                    "uri": format!("spotify:playlist:{playlist_id}"),
                    "offset": offset,
                    "limit": 100,
                    "enableWatchFeedEntrypoint": false,
                }),
            )
            .await?;
        let content = root
            .pointer("/data/playlistV2/content")
            .ok_or_else(|| SpotifyError::new("internal", "Spotify playlist response was empty"))?;
        let raw = content.get("items").and_then(|v| v.as_array()).cloned().unwrap_or_default();
        let items: Vec<Value> = raw
            .iter()
            .filter_map(|entry| {
                let data = entry.pointer("/itemV2/data")?;
                let uri = data
                    .get("uri")
                    .or_else(|| data.get("_uri"))
                    .and_then(|v| v.as_str())?;
                parse_track(data, uri)
            })
            .collect();
        let total = content.get("totalCount").and_then(|v| v.as_u64()).unwrap_or(raw.len() as u64);
        Ok(json!({ "items": items, "total": total, "raw": raw.len() }))
    }

    pub async fn playlist_info(&self, playlist_id: &str) -> Result<Value, SpotifyError> {
        if playlist_id == LIKED_ID {
            let page = self.tracks(LIKED_ID, 0).await?;
            return Ok(json!({
                "name": "Liked Songs",
                "owner": null,
                "imageUrl": LIKED_COVER,
                "total": page.get("total").and_then(|v| v.as_u64()).unwrap_or(0),
            }));
        }
        let root = self
            .gql(
                "fetchPlaylist",
                json!({
                    "uri": format!("spotify:playlist:{playlist_id}"),
                    "offset": 0,
                    "limit": 1,
                    "enableWatchFeedEntrypoint": false,
                }),
            )
            .await?;
        let pl = root.pointer("/data/playlistV2").unwrap_or(&Value::Null);
        Ok(json!({
            "name": pl.get("name").and_then(|v| v.as_str()).unwrap_or("Playlist"),
            "owner": pl.pointer("/ownerV2/data/name").and_then(|v| v.as_str()),
            "imageUrl": pl.pointer("/images/items/0/sources").and_then(largest_image),
            "total": pl.pointer("/content/totalCount").and_then(|v| v.as_u64()).unwrap_or(0),
        }))
    }

    pub async fn search_tracks(&self, query: &str) -> Result<Value, SpotifyError> {
        let root = self
            .gql(
                "searchTracks",
                json!({
                    "searchTerm": query,
                    "offset": 0,
                    "limit": 10,
                    "numberOfTopResults": 5,
                    "includeAudiobooks": false,
                    "includePreReleases": false,
                    "includeAuthors": false,
                }),
            )
            .await?;
        let items: Vec<Value> = root
            .pointer("/data/searchV2/tracksV2/items")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|entry| {
                        let data = entry.pointer("/item/data")?;
                        let uri = data.get("uri").and_then(|v| v.as_str())?;
                        parse_track(data, uri)
                    })
                    .collect()
            })
            .unwrap_or_default();
        Ok(Value::Array(items))
    }

    pub async fn canvas(&self, track_id: &str) -> Result<Value, SpotifyError> {
        let root = self
            .gql("canvas", json!({ "trackUri": format!("spotify:track:{track_id}") }))
            .await?;
        let url = root
            .pointer("/data/trackUnion/canvas/url")
            .and_then(|v| v.as_str())
            .filter(|u| u.starts_with("https://") && u.contains(".mp4"));
        Ok(json!({ "url": url }))
    }
}

fn totp_sha1(codes: &[u8], epoch_ms: u64) -> String {
    let secret: String = codes
        .iter()
        .enumerate()
        .map(|(i, code)| ((code ^ (((i % 33) + 9) as u8)) as u8).to_string())
        .collect();
    let counter = (epoch_ms / 1000 / 30).to_be_bytes();
    let key = secret.as_bytes();
    let mut k_pad = [0u8; 64];
    if key.len() > 64 {
        let mut h = Sha1::new();
        h.update(key);
        k_pad[..20].copy_from_slice(&h.finalize());
    } else {
        k_pad[..key.len()].copy_from_slice(key);
    }
    let mut ipad = [0x36u8; 64];
    let mut opad = [0x5cu8; 64];
    for i in 0..64 {
        ipad[i] ^= k_pad[i];
        opad[i] ^= k_pad[i];
    }
    let mut inner = Sha1::new();
    inner.update(ipad);
    inner.update(counter);
    let inner_hash = inner.finalize();

    let mut outer = Sha1::new();
    outer.update(opad);
    outer.update(inner_hash);
    let hash = outer.finalize();
    let offset = (hash[19] & 0x0f) as usize;
    let binary = (((hash[offset] & 0x7f) as u32) << 24)
        | ((hash[offset + 1] as u32) << 16)
        | ((hash[offset + 2] as u32) << 8)
        | (hash[offset + 3] as u32);
    format!("{:06}", binary % 1_000_000)
}

fn between<'a>(haystack: &'a str, start: &str, end: &str) -> Option<&'a str> {
    let i = haystack.find(start)?;
    let rest = &haystack[i + start.len()..];
    let j = rest.find(end)?;
    Some(&rest[..j])
}

fn extract_bundle_url(html: &str) -> Option<String> {
    let prefix = "https://open.spotifycdn.com/cdn/build/web-player/web-player.";
    let i = html.find(prefix)?;
    let rest = &html[i..];
    let j = rest.find(".js")?;
    Some(rest[..j + 3].to_string())
}

fn extract_newest_secret(script: &str) -> Option<(u32, Vec<u8>)> {
    let mut best: Option<(u32, Vec<u8>)> = None;
    let mut idx = 0;
    while let Some(pos) = script[idx..].find("{secret:") {
        let abs = idx + pos + 8;
        let quote = script.as_bytes().get(abs).copied()?;
        if quote == b'\'' || quote == b'"' {
            let mut end = abs + 1;
            let bytes = script.as_bytes();
            while end < bytes.len() {
                if bytes[end] == b'\\' {
                    end += 2;
                    continue;
                }
                if bytes[end] == quote {
                    break;
                }
                end += 1;
            }
            if end < bytes.len() {
                let raw_secret = &script[abs + 1..end];
                if let Some(vrest) = script.get(end + 1..end + 32) {
                    if let Some(vpos) = vrest.find(",version:") {
                        let digits: String = vrest[vpos + 9..]
                            .chars()
                            .take_while(|c| c.is_ascii_digit())
                            .collect();
                        if let Ok(ver) = digits.parse::<u32>() {
                            let decoded = unescape_js(raw_secret);
                            if best.as_ref().map(|(bv, _)| ver > *bv).unwrap_or(true) {
                                best = Some((ver, decoded.into_bytes()));
                            }
                        }
                    }
                }
            }
        }
        idx = abs;
    }
    best
}

fn unescape_js(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some('t') => out.push('\t'),
            Some('x') => {
                let hex_str: String = chars.by_ref().take(2).collect();
                if let Ok(v) = u8::from_str_radix(&hex_str, 16) {
                    out.push(v as char);
                }
            }
            Some('u') => {
                let hex_str: String = chars.by_ref().take(4).collect();
                if let Ok(v) = u32::from_str_radix(&hex_str, 16) {
                    if let Some(ch) = char::from_u32(v) {
                        out.push(ch);
                    }
                }
            }
            Some(other) => out.push(other),
            None => break,
        }
    }
    out
}

fn extract_query_hash(script: &str, op: &str) -> Option<String> {
    for q in ['"', '\''] {
        let needle = format!("{q}{op}{q}");
        let mut idx = 0;
        while let Some(pos) = script[idx..].find(&needle) {
            let abs = idx + pos + needle.len();
            if let Some(window) = script.get(abs..abs.saturating_add(120).min(script.len())) {
                if window.contains("query") {
                    for part in window.split(['"', '\'']) {
                        if part.len() == 64 && part.chars().all(|c| c.is_ascii_hexdigit()) {
                            return Some(part.to_string());
                        }
                    }
                }
            }
            idx = abs;
        }
    }
    None
}

fn extract_search_chunk_hash(bundle: &str) -> Option<String> {
    let i = bundle.find("\"xpui-routes-search\"")?;
    let before = &bundle[i.saturating_sub(24)..i];
    let digits: String = before.chars().rev().skip(1).take_while(|c| c.is_ascii_digit()).collect::<String>().chars().rev().collect();
    if digits.is_empty() {
        return None;
    }
    let needle = format!("{digits}:\"");
    let pos = bundle.find(&needle)?;
    let hash: String = bundle[pos + needle.len()..].chars().take(8).collect();
    if hash.len() == 8 && hash.chars().all(|c| c.is_ascii_hexdigit()) {
        Some(hash)
    } else {
        None
    }
}

fn largest_image(sources: &Value) -> Option<String> {
    sources
        .as_array()?
        .iter()
        .filter_map(|s| {
            let url = s.get("url")?.as_str()?;
            let w = s.get("width").and_then(|v| v.as_u64()).unwrap_or(0);
            Some((w, url.to_string()))
        })
        .max_by_key(|(w, _)| *w)
        .map(|(_, u)| u)
}

fn sized_image(sources: &Value, min_w: u64) -> Option<String> {
    let mut items: Vec<(u64, String)> = sources
        .as_array()?
        .iter()
        .filter_map(|s| {
            let url = s.get("url")?.as_str()?.to_string();
            let w = s.get("width").and_then(|v| v.as_u64()).unwrap_or(0);
            Some((w, url))
        })
        .collect();
    items.sort_by_key(|(w, _)| *w);
    items
        .iter()
        .find(|(w, _)| *w >= min_w)
        .or_else(|| items.last())
        .map(|(_, u)| u.clone())
}

fn parse_track(data: &Value, uri: &str) -> Option<Value> {
    let title = data.get("name")?.as_str()?.trim();
    if title.is_empty() {
        return None;
    }
    let id = uri.split(':').last()?;
    let artists: String = data
        .pointer("/artists/items")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|a| a.pointer("/profile/name").and_then(|n| n.as_str()))
                .filter(|n| !n.trim().is_empty())
                .collect::<Vec<_>>()
                .join(", ")
        })
        .unwrap_or_default();
    let album = data.pointer("/albumOfTrack/name").and_then(|v| v.as_str());
    let duration_ms = data
        .pointer("/trackDuration/totalMilliseconds")
        .or_else(|| data.pointer("/duration/totalMilliseconds"))
        .and_then(|v| v.as_u64())
        .unwrap_or(0);
    let image_url = data
        .pointer("/albumOfTrack/coverArt/sources")
        .and_then(|s| sized_image(s, 300));
    Some(json!({
        "id": id,
        "title": title,
        "artist": artists,
        "album": album,
        "durationMs": duration_ms,
        "imageUrl": image_url,
    }))
}
