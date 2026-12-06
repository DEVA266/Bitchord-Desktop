use parking_lot::Mutex;
use serde_json::{json, Value};
#[cfg(windows)]
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
#[cfg(unix)]
use std::os::unix::net::UnixStream;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

const DISCORD_CLIENT_ID: &str = "1312802411220271124";

#[cfg(windows)]
type IpcStream = File;
#[cfg(unix)]
type IpcStream = UnixStream;

pub struct DiscordService {
    pipe: Arc<Mutex<Option<IpcStream>>>,
    state: Arc<Mutex<DiscordInner>>,
}

struct DiscordInner {
    enabled: bool,
    connected: bool,
    gateway: &'static str,
    user: Option<Value>,
    problem: Option<String>,
}

impl DiscordService {
    pub fn new() -> Self {
        Self {
            pipe: Arc::new(Mutex::new(None)),
            state: Arc::new(Mutex::new(DiscordInner {
                enabled: true,
                connected: false,
                gateway: "off",
                user: None,
                problem: None,
            })),
        }
    }

    pub fn state_json(&self) -> Value {
        let g = self.state.lock();
        json!({
            "available": true,
            "connected": g.connected,
            "enabled": g.enabled,
            "user": g.user,
            "gateway": g.gateway,
            "problem": g.problem,
        })
    }

    pub fn connect(&self) -> Value {
        self.ensure_connected();
        self.state_json()
    }

    pub fn disconnect(&self) -> Value {
        *self.pipe.lock() = None;
        let mut s = self.state.lock();
        s.connected = false;
        s.gateway = "off";
        s.user = None;
        s.problem = None;
        drop(s);
        self.state_json()
    }

    pub fn set_enabled(&self, enabled: bool) -> Value {
        {
            let mut s = self.state.lock();
            s.enabled = enabled;
            if !enabled {
                *self.pipe.lock() = None;
                s.gateway = "off";
            }
        }
        if enabled {
            self.ensure_connected();
        }
        self.state_json()
    }

    pub fn update_presence(&self, track: Option<Value>, options: Value) -> Result<(), String> {
        let enabled = self.state.lock().enabled;
        if !enabled {
            return Ok(());
        }
        if !self.ensure_connected() {
            return Ok(());
        }

        let Some(t) = track else {
            let payload = json!({
                "cmd": "SET_ACTIVITY",
                "args": { "pid": std::process::id(), "activity": Value::Null },
                "nonce": format!("bc-{}", now_ms()),
            });
            return self.send_frame(1, &payload);
        };

        let title = t.get("title").and_then(|v| v.as_str()).unwrap_or("Unknown Track");
        let artist = t.get("artist").and_then(|v| v.as_str()).unwrap_or("");
        let album = t.get("album").and_then(|v| v.as_str());
        let artwork = t.get("artworkUrl").and_then(|v| v.as_str());
        let video_id = t.get("videoId").and_then(|v| v.as_str()).unwrap_or("");
        let pos_ms = t.get("positionMs").and_then(|v| v.as_i64()).unwrap_or(0).max(0);
        let dur_ms = t.get("durationMs").and_then(|v| v.as_i64()).unwrap_or(0).max(0);

        let activity_type = match options.get("activityType").and_then(|v| v.as_str()) {
            Some("playing") => 0,
            Some("watching") => 3,
            Some("competing") => 5,
            _ => 2, // Listening
        };

        let use_details = options.get("useDetails").and_then(|v| v.as_bool()).unwrap_or(false);
        let custom_name = options
            .get("activityName")
            .and_then(|v| v.as_str())
            .map(|s| s.trim())
            .filter(|s| !s.is_empty());

        let (details, state_text) = if use_details || artist.is_empty() {
            (title.to_string(), if artist.is_empty() { None } else { Some(artist.to_string()) })
        } else {
            (title.to_string(), Some(artist.to_string()))
        };

        let now = (now_ms() / 1000) as i64;
        let start = now - (pos_ms / 1000);
        let mut timestamps = json!({ "start": start });
        if dur_ms > 0 {
            timestamps["end"] = json!(start + (dur_ms / 1000));
        }

        let mut assets = serde_json::Map::new();
        if let Some(art) = artwork {
            assets.insert("large_image".to_string(), json!(art));
        }
        if let Some(alb) = album {
            if !alb.is_empty() {
                assets.insert("large_text".to_string(), json!(alb));
            }
        }
        if let Some(name) = custom_name {
            assets.insert("small_text".to_string(), json!(name));
        }

        let mut activity = json!({
            "type": activity_type,
            "details": details,
            "timestamps": timestamps,
        });
        if let Some(st) = state_text {
            activity["state"] = json!(st);
        }
        if !assets.is_empty() {
            activity["assets"] = Value::Object(assets);
        }
        if !video_id.is_empty() && !video_id.starts_with("src:") {
            let show_b1 = options.get("button1Visible").and_then(|v| v.as_bool()).unwrap_or(true);
            if show_b1 {
                let b1_text = options
                    .get("button1Text")
                    .and_then(|v| v.as_str())
                    .map(|s| s.trim())
                    .filter(|s| !s.is_empty())
                    .unwrap_or("Listen on BitChord");
                activity["buttons"] = json!([{
                    "label": b1_text,
                    "url": format!("https://music.youtube.com/watch?v={video_id}")
                }]);
            }
        }

        let payload = json!({
            "cmd": "SET_ACTIVITY",
            "args": {
                "pid": std::process::id(),
                "activity": activity,
            },
            "nonce": format!("bc-{}", now_ms()),
        });
        self.send_frame(1, &payload)
    }

    fn ensure_connected(&self) -> bool {
        if self.pipe.lock().is_some() {
            return true;
        }
        let client_id = std::env::var("BITCHORD_DISCORD_CLIENT_ID")
            .unwrap_or_else(|_| DISCORD_CLIENT_ID.to_string());
        for mut f in open_discord_ipc_candidates() {
            let handshake = json!({ "v": 1, "client_id": client_id });
            if write_ipc_frame(&mut f, 0, &handshake).is_ok() {
                if let Ok((_op, reply)) = read_ipc_frame(&mut f) {
                    let user = reply.pointer("/data/user").map(|u| {
                        let username = u.get("username").and_then(|v| v.as_str()).unwrap_or("Discord");
                        let name = u.get("global_name").and_then(|v| v.as_str()).unwrap_or(username);
                        let id = u.get("id").and_then(|v| v.as_str()).unwrap_or("");
                        let avatar = u.get("avatar").and_then(|v| v.as_str()).map(|a| {
                            format!("https://cdn.discordapp.com/avatars/{id}/{a}.png")
                        });
                        json!({ "name": name, "username": username, "avatarUrl": avatar })
                    });
                    *self.pipe.lock() = Some(f);
                    let mut s = self.state.lock();
                    s.connected = true;
                    s.gateway = "ready";
                    s.user = user;
                    s.problem = None;
                    return true;
                }
            }
        }
        let mut s = self.state.lock();
        s.connected = false;
        s.gateway = "off";
        s.problem = Some("Discord desktop app not running".to_string());
        false
    }

    fn send_frame(&self, op: u32, payload: &Value) -> Result<(), String> {
        let mut guard = self.pipe.lock();
        let Some(ref mut f) = *guard else {
            return Ok(());
        };
        if let Err(e) = write_ipc_frame(f, op, payload) {
            *guard = None;
            let mut s = self.state.lock();
            s.gateway = "error";
            s.problem = Some(e.clone());
            return Err(e);
        }
        let _ = read_ipc_frame(f);
        Ok(())
    }
}

#[cfg(windows)]
fn open_discord_ipc_candidates() -> Vec<IpcStream> {
    let mut out = Vec::new();
    for idx in 0..10 {
        let path = format!(r"\\.\pipe\discord-ipc-{idx}");
        if let Ok(f) = OpenOptions::new().read(true).write(true).open(&path) {
            out.push(f);
        }
    }
    out
}

#[cfg(unix)]
fn open_discord_ipc_candidates() -> Vec<IpcStream> {
    let mut dirs: Vec<String> = ["XDG_RUNTIME_DIR", "TMPDIR", "TMP", "TEMP"]
        .iter()
        .filter_map(|var| std::env::var(var).ok())
        .map(|s| s.trim_end_matches('/').to_string())
        .filter(|s| !s.is_empty())
        .collect();
    dirs.push("/tmp".to_string());
    dirs.dedup();

    let mut out = Vec::new();
    for dir in &dirs {
        let base = std::path::Path::new(dir);
        for sub in ["", "app/com.discordapp.Discord", "snap.discord"] {
            let folder = if sub.is_empty() {
                base.to_path_buf()
            } else {
                base.join(sub)
            };
            for idx in 0..10 {
                let sock = folder.join(format!("discord-ipc-{idx}"));
                if let Ok(stream) = UnixStream::connect(&sock) {
                    let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(2)));
                    let _ = stream.set_write_timeout(Some(std::time::Duration::from_secs(2)));
                    out.push(stream);
                }
            }
        }
    }
    out
}

fn write_ipc_frame(f: &mut IpcStream, op: u32, payload: &Value) -> Result<(), String> {
    let bytes = serde_json::to_vec(payload).map_err(|e| e.to_string())?;
    let mut header = [0u8; 8];
    header[..4].copy_from_slice(&op.to_le_bytes());
    header[4..8].copy_from_slice(&(bytes.len() as u32).to_le_bytes());
    f.write_all(&header).map_err(|e| e.to_string())?;
    f.write_all(&bytes).map_err(|e| e.to_string())?;
    f.flush().map_err(|e| e.to_string())
}

fn read_ipc_frame(f: &mut IpcStream) -> Result<(u32, Value), String> {
    let mut header = [0u8; 8];
    f.read_exact(&mut header).map_err(|e| e.to_string())?;
    let op = u32::from_le_bytes([header[0], header[1], header[2], header[3]]);
    let len = u32::from_le_bytes([header[4], header[5], header[6], header[7]]) as usize;
    if len > 1_048_576 {
        return Err("IPC frame too large".to_string());
    }
    let mut buf = vec![0u8; len];
    f.read_exact(&mut buf).map_err(|e| e.to_string())?;
    let val = serde_json::from_slice(&buf).unwrap_or(Value::Null);
    Ok((op, val))
}

fn now_ms() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}
