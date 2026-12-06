use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use chrono::{Datelike, Duration as ChronoDuration, Local, NaiveDate, Timelike};
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use flate2::Compression;
use parking_lot::Mutex;
use rand_core::{OsRng, RngCore};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter, Manager};
use url::Url;

use crate::storage::{
    atomic_write, delete_secret, listening_dir, listening_peers_dir, listening_phone_synced_dir,
    listening_synced_dir, read_secret_json, write_secret_json,
};

// ── Android-compatible ListeningStats / StoredBucket schema ─────────────────

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct DayStats {
    #[serde(default)]
    pub ms: i64,
    #[serde(default)]
    pub plays: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct TrackEntry {
    pub id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub artist: String,
    #[serde(default)]
    pub album: Option<String>,
    #[serde(default)]
    pub album_id: Option<String>,
    #[serde(default)]
    pub artist_id: Option<String>,
    #[serde(default)]
    pub art: Option<String>,
    #[serde(default)]
    pub ms: i64,
    #[serde(default)]
    pub plays: i32,
    #[serde(default)]
    pub last: i64,
    #[serde(default)]
    pub days: HashMap<String, DayStats>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct NameEntry {
    pub name: String,
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub sub: Option<String>,
    #[serde(default)]
    pub art: Option<String>,
    #[serde(default)]
    pub ms: i64,
    #[serde(default)]
    pub plays: i32,
    #[serde(default)]
    pub days: HashMap<String, DayStats>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredBucket {
    #[serde(default = "default_bucket_version")]
    pub version: i32,
    pub month: String,
    #[serde(default)]
    pub tracks: Vec<TrackEntry>,
    #[serde(default)]
    pub artists: Vec<NameEntry>,
    #[serde(default)]
    pub albums: Vec<NameEntry>,
    #[serde(default = "default_hours")]
    pub hours: Vec<i64>,
    #[serde(default)]
    pub days: HashMap<i32, i64>,
    #[serde(default)]
    pub track_days: Option<HashMap<String, DayStats>>,
    #[serde(default)]
    pub artist_days: Option<HashMap<String, DayStats>>,
    #[serde(default)]
    pub album_days: Option<HashMap<String, DayStats>>,
}

fn default_bucket_version() -> i32 {
    1
}

fn default_hours() -> Vec<i64> {
    vec![0; 24]
}

impl StoredBucket {
    pub fn empty(month: String) -> Self {
        Self {
            version: 1,
            month,
            tracks: Vec::new(),
            artists: Vec::new(),
            albums: Vec::new(),
            hours: vec![0; 24],
            days: HashMap::new(),
            track_days: Some(HashMap::new()),
            artist_days: Some(HashMap::new()),
            album_days: Some(HashMap::new()),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupPrefValue {
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub value: Option<String>,
    #[serde(default)]
    pub values: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupFile {
    pub app: String,
    pub version: i32,
    #[serde(default)]
    pub version_name: String,
    #[serde(default)]
    pub exported_at: String,
    #[serde(default)]
    pub settings: HashMap<String, BackupPrefValue>,
    #[serde(default)]
    pub listening: Vec<StoredBucket>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceManifest {
    #[serde(default = "default_bucket_version")]
    pub schema: i32,
    pub device_id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub owner_install: String,
    #[serde(default)]
    pub updated_at: i64,
    #[serde(default)]
    pub version_name: String,
    #[serde(default)]
    pub months: HashMap<String, String>,
    #[serde(default)]
    pub settings: HashMap<String, BackupPrefValue>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PeerIndex {
    pub device_id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub updated_at: i64,
    #[serde(default)]
    pub months: HashMap<String, String>,
}

// ── Recorder & Replay Summary ───────────────────────────────────────────────

const MAX_STEP_MS: i64 = 8_000;
const PLAY_FLOOR_MS: i64 = 30_000;
const PLAY_CEILING_MS: i64 = 4 * 60 * 1000;

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordSampleInput {
    pub video_id: String,
    pub title: String,
    pub artist: String,
    pub album_name: Option<String>,
    pub album_id: Option<String>,
    pub artist_id: Option<String>,
    pub thumbnail_url: Option<String>,
    pub duration_ms: i64,
}

#[derive(Default)]
struct RecorderState {
    current_id: Option<String>,
    last_sample_at: i64,
    played_this_track: i64,
    play_counted: bool,
}

// ── Google Drive Sync State ─────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct DriveSecrets {
    pub refresh_token: String,
    #[serde(default)]
    pub access_token: Option<String>,
    #[serde(default)]
    pub expires_at_ms: i64,
    #[serde(default)]
    pub client_id: String,
    #[serde(default)]
    pub client_secret: String,
    #[serde(default)]
    pub scope_mode: String, // "appdata" or "drivefile"
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DriveSyncConfig {
    #[serde(default)]
    pub account: Option<String>,
    #[serde(default)]
    pub account_name: Option<String>,
    #[serde(default = "default_freq")]
    pub frequency: String, // "OFF" | "DAILY" | "WEEKLY" | "MONTHLY"
    #[serde(default)]
    pub last_sync_at: i64,
    #[serde(default)]
    pub last_error: Option<String>,
    #[serde(default)]
    pub needs_sign_in: bool,
    pub install_id: String,
    #[serde(default)]
    pub device_id: Option<String>,
    #[serde(default)]
    pub device_name: String,
    #[serde(default)]
    pub adopted_manifest_at: Option<String>,
    #[serde(default)]
    pub forked_to: Option<String>,
    #[serde(default)]
    pub custom_client_id: Option<String>,
    #[serde(default)]
    pub custom_client_secret: Option<String>,
    #[serde(default = "default_scope_mode")]
    pub scope_mode: String,
    #[serde(default)]
    pub linked_email: Option<String>,
    #[serde(default)]
    pub linked_name: Option<String>,
    #[serde(default)]
    pub sync_folder: Option<String>,
    #[serde(default)]
    pub last_folder_sync_at: i64,
    #[serde(default)]
    pub include_peer_stats: bool,
    #[serde(default)]
    pub last_phone_sync_at: i64,
}

fn default_freq() -> String {
    "DAILY".to_string()
}

fn default_scope_mode() -> String {
    if option_env!("BITCHORD_GOOGLE_CLIENT_ID").is_some() {
        "appdata".to_string()
    } else {
        "drivefile".to_string()
    }
}

impl Default for DriveSyncConfig {
    fn default() -> Self {
        Self {
            account: None,
            account_name: None,
            frequency: "DAILY".to_string(),
            last_sync_at: 0,
            last_error: None,
            needs_sign_in: false,
            install_id: uuid::Uuid::new_v4().to_string(),
            device_id: None,
            device_name: default_pc_name(),
            adopted_manifest_at: None,
            forked_to: None,
            custom_client_id: None,
            custom_client_secret: None,
            scope_mode: default_scope_mode(),
            linked_email: None,
            linked_name: None,
            sync_folder: None,
            last_folder_sync_at: 0,
            include_peer_stats: false,
            last_phone_sync_at: 0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteDevice {
    pub device_id: String,
    pub name: String,
    pub updated_at: i64,
    pub months: usize,
    pub size_bytes: i64,
    pub manifest: DeviceManifest,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct DriveFile {
    id: String,
    name: String,
    #[serde(rename = "md5Checksum")]
    md5: Option<String>,
    #[serde(rename = "modifiedTime")]
    modified_time: Option<String>,
    size: Option<String>,
    #[serde(rename = "appProperties")]
    app_properties: Option<HashMap<String, String>>,
}

fn desktop_version_name() -> String {
    let os_tag = if cfg!(target_os = "linux") {
        "linux"
    } else if cfg!(target_os = "macos") {
        "macos"
    } else {
        "windows"
    };
    format!("{}-{os_tag}", env!("CARGO_PKG_VERSION"))
}

fn is_desktop_backup_version(version_name: &str) -> bool {
    version_name.ends_with("-windows")
        || version_name.ends_with("-linux")
        || version_name.ends_with("-macos")
}

fn default_pc_name() -> String {
    #[cfg(target_os = "macos")]
    {
        if let Ok(out) = std::process::Command::new("scutil")
            .args(["--get", "ComputerName"])
            .output()
        {
            if out.status.success() {
                let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
                if !s.is_empty() {
                    return s;
                }
            }
        }
        if let Ok(h) = std::env::var("HOSTNAME") {
            let trimmed = h.trim().trim_end_matches(".local");
            if !trimmed.is_empty() {
                return trimmed.to_string();
            }
        }
        return "Mac".to_string();
    }
    #[cfg(windows)]
    {
        std::env::var("COMPUTERNAME")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "Windows PC".to_string())
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        std::env::var("HOSTNAME")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .or_else(|| {
                std::fs::read_to_string("/etc/hostname")
                    .ok()
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
            })
            .unwrap_or_else(|| "Linux PC".to_string())
    }
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

pub struct StatsAndSyncService {
    http: reqwest::Client,
    stats_lock: Arc<Mutex<()>>,
    recorder: Arc<Mutex<RecorderState>>,
    sync_cfg: Arc<Mutex<DriveSyncConfig>>,
    sync_mutex: Arc<tokio::sync::Mutex<()>>,
}

impl StatsAndSyncService {
    pub fn new() -> Self {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(60))
            .build()
            .expect("drive reqwest client");
        let cfg = load_drive_cfg();
        Self {
            http,
            stats_lock: Arc::new(Mutex::new(())),
            recorder: Arc::new(Mutex::new(RecorderState::default())),
            sync_cfg: Arc::new(Mutex::new(cfg)),
            sync_mutex: Arc::new(tokio::sync::Mutex::new(())),
        }
    }

    // ── Listening Stats Recording & Reading ─────────────────────────────────

    pub fn record_sample(&self, sample: RecordSampleInput) {
        if sample.video_id.trim().is_empty() {
            return;
        }
        let now = now_ms();
        let (step, counts_as_play) = {
            let mut rec = self.recorder.lock();
            if rec.current_id.as_deref() != Some(sample.video_id.as_str()) {
                rec.current_id = Some(sample.video_id.clone());
                rec.last_sample_at = now;
                rec.played_this_track = 0;
                rec.play_counted = false;
                return;
            }
            let step = (now - rec.last_sample_at).clamp(0, MAX_STEP_MS);
            rec.last_sample_at = now;
            if step <= 0 {
                return;
            }
            rec.played_this_track += step;
            let len = sample.duration_ms.max(0);
            let threshold = if len > 0 {
                (len / 2).min(PLAY_CEILING_MS).max(PLAY_FLOOR_MS)
            } else {
                PLAY_FLOOR_MS
            };
            let counts = !rec.play_counted && rec.played_this_track >= threshold;
            if counts {
                rec.play_counted = true;
            }
            (step, counts)
        };

        let local_now = Local::now();
        let month_key = format!("{:04}-{:02}", local_now.year(), local_now.month());
        let day_key = format!("{:04}-{:02}-{:02}", local_now.year(), local_now.month(), local_now.day());
        let day_num = local_now.day() as i32;
        let hour_idx = local_now.hour() as usize;

        let _guard = self.stats_lock.lock();
        let mut bucket = read_own_bucket(&month_key).unwrap_or_else(|| StoredBucket::empty(month_key.clone()));

        if let Some(track) = bucket.tracks.iter_mut().find(|t| t.id == sample.video_id) {
            track.ms += step;
            track.last = now;
            if track.album.is_none() {
                track.album = sample.album_name.clone();
            }
            if track.album_id.is_none() {
                track.album_id = sample.album_id.clone();
            }
            if track.artist_id.is_none() {
                track.artist_id = sample.artist_id.clone();
            }
            if track.art.is_none() {
                track.art = sample.thumbnail_url.clone();
            }
            if counts_as_play {
                track.plays += 1;
            }
            let d = track.days.entry(day_key.clone()).or_default();
            d.ms += step;
            if counts_as_play {
                d.plays += 1;
            }
        } else {
            let mut days = HashMap::new();
            days.insert(
                day_key.clone(),
                DayStats {
                    ms: step,
                    plays: if counts_as_play { 1 } else { 0 },
                },
            );
            bucket.tracks.push(TrackEntry {
                id: sample.video_id.clone(),
                title: sample.title.clone(),
                artist: sample.artist.clone(),
                album: sample.album_name.clone(),
                album_id: sample.album_id.clone(),
                artist_id: sample.artist_id.clone(),
                art: sample.thumbnail_url.clone(),
                ms: step,
                plays: if counts_as_play { 1 } else { 0 },
                last: now,
                days,
            });
        }

        if let Some(lead_artist) = primary_artist(&sample.artist) {
            let lead_lower = lead_artist.to_lowercase();
            if let Some(a) = bucket.artists.iter_mut().find(|x| {
                primary_artist(&x.name)
                    .unwrap_or_else(|| x.name.clone())
                    .to_lowercase()
                    == lead_lower
            }) {
                a.ms += step;
                if counts_as_play {
                    a.plays += 1;
                }
                if a.id.is_none() {
                    a.id = sample.artist_id.clone();
                }
                let d = a.days.entry(day_key.clone()).or_default();
                d.ms += step;
                if counts_as_play {
                    d.plays += 1;
                }
            } else {
                let mut days = HashMap::new();
                days.insert(
                    day_key.clone(),
                    DayStats {
                        ms: step,
                        plays: if counts_as_play { 1 } else { 0 },
                    },
                );
                bucket.artists.push(NameEntry {
                    name: lead_artist,
                    id: sample.artist_id.clone(),
                    sub: None,
                    art: sample.thumbnail_url.clone(),
                    ms: step,
                    plays: if counts_as_play { 1 } else { 0 },
                    days,
                });
            }
        }

        if let Some(alb) = sample.album_name.as_ref().map(|s| s.trim()).filter(|s| !s.is_empty()) {
            let key = album_key(sample.album_id.as_deref(), alb, &sample.artist);
            if let Some(entry) = bucket
                .albums
                .iter_mut()
                .find(|x| album_key(x.id.as_deref(), &x.name, x.sub.as_deref().unwrap_or("")) == key)
            {
                entry.ms += step;
                if counts_as_play {
                    entry.plays += 1;
                }
                if entry.id.is_none() {
                    entry.id = sample.album_id.clone();
                }
                let d = entry.days.entry(day_key.clone()).or_default();
                d.ms += step;
                if counts_as_play {
                    d.plays += 1;
                }
            } else {
                let mut days = HashMap::new();
                days.insert(
                    day_key.clone(),
                    DayStats {
                        ms: step,
                        plays: if counts_as_play { 1 } else { 0 },
                    },
                );
                bucket.albums.push(NameEntry {
                    name: alb.to_string(),
                    id: sample.album_id.clone(),
                    sub: Some(sample.artist.clone()),
                    art: sample.thumbnail_url.clone(),
                    ms: step,
                    plays: if counts_as_play { 1 } else { 0 },
                    days,
                });
            }
        }

        if bucket.hours.len() < 24 {
            bucket.hours.resize(24, 0);
        }
        if hour_idx < 24 {
            bucket.hours[hour_idx] += step;
        }
        *bucket.days.entry(day_num).or_insert(0) += step;

        let td = bucket.track_days.get_or_insert_with(HashMap::new);
        let t_day = td.entry(day_key.clone()).or_default();
        t_day.ms += step;
        if counts_as_play {
            t_day.plays += 1;
        }

        let _ = write_own_bucket(&bucket);
    }

    pub fn stop_recorder(&self) {
        let mut rec = self.recorder.lock();
        rec.current_id = None;
        rec.played_this_track = 0;
        rec.play_counted = false;
    }

    pub fn summary(&self, period: &str) -> Value {
        let _guard = self.stats_lock.lock();
        let include_peers = self.sync_cfg.lock().include_peer_stats;
        let today = Local::now().date_naive();
        let months = all_months(include_peers);
        let since = months.first().cloned();

        let (week_start, week_end) = if period == "THIS_WEEK" {
            let wd = today.weekday().num_days_from_monday() as i64;
            let start = today - ChronoDuration::days(wd);
            (Some(start), Some(today))
        } else {
            (None, None)
        };

        let mut tracks_map: HashMap<String, TrackEntry> = HashMap::new();
        let mut artists_map: HashMap<String, NameEntry> = HashMap::new();
        let mut albums_map: HashMap<String, NameEntry> = HashMap::new();
        let mut hours = vec![0i64; 24];
        let mut day_ms: BTreeMap<String, i64> = BTreeMap::new();

        for month in &months {
            if !period_covers(period, month, today, week_start, week_end) {
                continue;
            }
            for bucket in buckets_for_month(month, include_peers) {
                for t in bucket.tracks {
                    tracks_map
                        .entry(t.id.clone())
                        .and_modify(|e| absorb_track(e, &t))
                        .or_insert(t);
                }
                for a in bucket.artists {
                    let lead = primary_artist(&a.name).unwrap_or_else(|| a.name.clone());
                    let key = lead.to_lowercase();
                    artists_map
                        .entry(key)
                        .and_modify(|e| absorb_name(e, &a))
                        .or_insert_with(|| NameEntry { name: lead, ..a });
                }
                for alb in bucket.albums {
                    let key = album_key(alb.id.as_deref(), &alb.name, alb.sub.as_deref().unwrap_or(""));
                    albums_map
                        .entry(key)
                        .and_modify(|e| absorb_name(e, &alb))
                        .or_insert(alb);
                }
                for (i, v) in bucket.hours.iter().enumerate().take(24) {
                    hours[i] += *v;
                }
                for (day, ms) in bucket.days {
                    let date_str = format!("{}-{:02}", bucket.month, day);
                    if let (Some(ws), Some(we)) = (week_start, week_end) {
                        if let Ok(d) = NaiveDate::parse_from_str(&date_str, "%Y-%m-%d") {
                            if d < ws || d > we {
                                continue;
                            }
                        }
                    }
                    *day_ms.entry(date_str).or_insert(0) += ms;
                }
            }
        }

        let mut songs: Vec<Value> = tracks_map
            .values()
            .filter_map(|t| {
                let (ms, plays) = if let (Some(ws), Some(we)) = (week_start, week_end) {
                    sum_week_range(&t.days, ws, we)
                } else {
                    (t.ms, t.plays)
                };
                if ms <= 0 && plays <= 0 {
                    return None;
                }
                Some((ms, plays, t))
            })
            .map(|(ms, plays, t)| {
                json!({
                    "song": {
                        "videoId": t.id,
                        "title": t.title,
                        "artist": t.artist,
                        "thumbnailUrl": t.art,
                        "artistId": t.artist_id,
                        "albumId": t.album_id,
                        "albumName": t.album,
                    },
                    "ms": ms,
                    "plays": plays,
                })
            })
            .collect();
        songs.sort_by(|a, b| {
            let ams = a.get("ms").and_then(|v| v.as_i64()).unwrap_or(0);
            let bms = b.get("ms").and_then(|v| v.as_i64()).unwrap_or(0);
            bms.cmp(&ams)
        });

        let mut artists: Vec<Value> = artists_map
            .values()
            .filter_map(|a| {
                let (ms, plays) = if let (Some(ws), Some(we)) = (week_start, week_end) {
                    sum_week_range(&a.days, ws, we)
                } else {
                    (a.ms, a.plays)
                };
                if ms <= 0 && plays <= 0 {
                    return None;
                }
                Some(json!({
                    "title": a.name,
                    "subtitle": a.sub,
                    "artworkUrl": a.art,
                    "browseId": a.id,
                    "ms": ms,
                    "plays": plays,
                }))
            })
            .collect();
        artists.sort_by(|a, b| {
            b.get("ms").and_then(|v| v.as_i64()).unwrap_or(0).cmp(&a.get("ms").and_then(|v| v.as_i64()).unwrap_or(0))
        });

        let mut albums: Vec<Value> = albums_map
            .values()
            .filter_map(|a| {
                let (ms, plays) = if let (Some(ws), Some(we)) = (week_start, week_end) {
                    sum_week_range(&a.days, ws, we)
                } else {
                    (a.ms, a.plays)
                };
                if ms <= 0 && plays <= 0 {
                    return None;
                }
                Some(json!({
                    "title": a.name,
                    "subtitle": a.sub,
                    "artworkUrl": a.art,
                    "browseId": a.id,
                    "ms": ms,
                    "plays": plays,
                }))
            })
            .collect();
        albums.sort_by(|a, b| {
            b.get("ms").and_then(|v| v.as_i64()).unwrap_or(0).cmp(&a.get("ms").and_then(|v| v.as_i64()).unwrap_or(0))
        });

        let total_ms: i64 = songs.iter().filter_map(|s| s.get("ms").and_then(|v| v.as_i64())).sum();
        let total_plays: i64 = songs.iter().filter_map(|s| s.get("plays").and_then(|v| v.as_i64())).sum();
        let busiest = day_ms.iter().max_by_key(|(_, v)| *v).map(|(k, v)| (k.clone(), *v));
        let peak_hour = hours
            .iter()
            .enumerate()
            .filter(|(_, v)| **v > 0)
            .max_by_key(|(_, v)| *v)
            .map(|(i, _)| i);

        let peers = if include_peers { list_peers() } else { Vec::new() };
        let label = match period {
            "THIS_WEEK" => "This week".to_string(),
            "THIS_MONTH" => Local::now().format("%B %Y").to_string(),
            "THIS_YEAR" => today.year().to_string(),
            _ => "All time".to_string(),
        };

        json!({
            "period": period,
            "label": label,
            "totalMs": total_ms,
            "totalPlays": total_plays,
            "minutes": total_ms / 60_000,
            "hours": total_ms / 3_600_000,
            "songs": songs,
            "artists": artists,
            "albums": albums,
            "hourOfDay": hours,
            "peakHour": peak_hour,
            "busiestDay": busiest.as_ref().map(|b| &b.0),
            "busiestDayMs": busiest.as_ref().map(|b| b.1).unwrap_or(0),
            "distinctSongs": songs.len(),
            "distinctArtists": artists.len(),
            "distinctAlbums": albums.len(),
            "since": since,
            "peers": peers,
        })
    }

    pub fn export_backup_json(&self) -> Result<String, String> {
        let _guard = self.stats_lock.lock();
        let listening = read_all_own_buckets();
        let file = BackupFile {
            app: "bitchord".to_string(),
            version: 1,
            version_name: desktop_version_name(),
            exported_at: chrono::Utc::now().to_rfc3339(),
            settings: HashMap::new(),
            listening,
        };
        serde_json::to_string_pretty(&file).map_err(|e| e.to_string())
    }

    pub fn import_backup_json(&self, raw: &str) -> Result<Value, String> {
        let file: BackupFile =
            serde_json::from_str(raw).map_err(|_| "That doesn't look like a BitChord backup".to_string())?;
        if file.app != "bitchord" {
            return Err("That backup is from another app".to_string());
        }
        if file.version > 1 {
            return Err("That backup was written by a newer version of BitChord".to_string());
        }
        let _guard = self.stats_lock.lock();
        if is_desktop_backup_version(&file.version_name) {
            clear_own_buckets();
            for b in &file.listening {
                write_own_bucket(b).map_err(|e| e.to_string())?;
            }
        } else {
            let now = now_ms();
            let peer_id = "android-backup";
            let label = format!("Android Phone ({})", if file.version_name.is_empty() { "Backup" } else { &file.version_name });
            touch_peer(peer_id, &label, now);
            for b in &file.listening {
                if let Ok(bytes) = serde_json::to_vec(b) {
                    let hash = hex::encode(Sha256::digest(&bytes));
                    put_peer_month(peer_id, &label, now, &b.month, &bytes, &hash);
                }
            }
        }
        Ok(json!({
            "months": file.listening.len(),
            "settings": file.settings.len(),
            "from": file.version_name,
            "at": file.exported_at,
        }))
    }

    pub fn merge_pc_into_phone_backup(
        &self,
        phone_json: &str,
        full_history: bool,
        save_to_folder: Option<&str>,
    ) -> Result<Value, String> {
        let mut phone_file: BackupFile = serde_json::from_str(phone_json)
            .map_err(|_| "That doesn't look like a BitChord backup file (.json)".to_string())?;
        if phone_file.app != "bitchord" {
            return Err("That backup is from another app".to_string());
        }
        if phone_file.version > 1 {
            return Err("That backup was written by a newer version of BitChord".to_string());
        }
        if is_desktop_backup_version(&phone_file.version_name) {
            return Err("Please select your Android phone's exported bitchord-backup-*.json file.".to_string());
        }

        let _guard = self.stats_lock.lock();
        let own_buckets = read_all_own_buckets();
        let snapshot_dir = listening_phone_synced_dir();
        let (merged_months, added_ms) =
            merge_pc_delta_into_backup(&mut phone_file, &own_buckets, &snapshot_dir, full_history)?;

        let out_json = serde_json::to_string_pretty(&phone_file).map_err(|e| e.to_string())?;
        let date_tag = Local::now().format("%Y-%m-%d").to_string();
        let file_name = format!("bitchord-pc+phone-{date_tag}.json");
        let saved_path = if let Some(folder) = save_to_folder.map(str::trim).filter(|s| !s.is_empty()) {
            let p = std::path::PathBuf::from(folder);
            if p.is_dir() {
                let target = p.join(&file_name);
                atomic_write(&target, out_json.as_bytes()).map_err(|e| format!("Failed writing sync file: {e}"))?;
                Some(target.to_string_lossy().into_owned())
            } else {
                None
            }
        } else {
            None
        };

        let now = now_ms();
        {
            let mut cfg = self.sync_cfg.lock();
            cfg.last_phone_sync_at = now;
            if let Some(folder) = save_to_folder.map(str::trim).filter(|s| !s.is_empty()) {
                if std::path::Path::new(folder).is_dir() {
                    cfg.sync_folder = Some(folder.to_string());
                    cfg.last_folder_sync_at = now;
                }
            }
            save_drive_cfg(&cfg);
        }

        Ok(json!({
            "jsonText": out_json,
            "fileName": file_name,
            "savedPath": saved_path,
            "mergedMonths": merged_months,
            "addedMinutes": added_ms / 60_000,
            "state": self.drive_state(),
        }))
    }

    pub fn auto_sync_latest_phone_backup_in_folder(
        &self,
        folder_path: &str,
        full_history: bool,
    ) -> Result<Value, String> {
        let dir = std::path::PathBuf::from(folder_path.trim());
        if !dir.is_dir() {
            return Err(format!("Folder does not exist: {folder_path}"));
        }
        let mut candidates: Vec<(std::time::SystemTime, std::path::PathBuf)> = Vec::new();
        if let Ok(entries) = fs::read_dir(&dir) {
            for entry in entries.flatten() {
                let p = entry.path();
                if !p.is_file() {
                    continue;
                }
                let lower = p
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("")
                    .to_ascii_lowercase();
                if lower.starts_with("bitchord-backup") && lower.ends_with(".json") {
                    let mtime = entry
                        .metadata()
                        .and_then(|m| m.modified())
                        .unwrap_or(std::time::UNIX_EPOCH);
                    candidates.push((mtime, p));
                }
            }
        }
        candidates.sort_by(|a, b| b.0.cmp(&a.0));
        for (_, p) in candidates {
            if let Ok(raw) = fs::read_to_string(&p) {
                if let Ok(parsed) = serde_json::from_str::<BackupFile>(&raw) {
                    if parsed.app == "bitchord" && !is_desktop_backup_version(&parsed.version_name) {
                        return self.merge_pc_into_phone_backup(&raw, full_history, Some(folder_path));
                    }
                }
            }
        }
        Err(format!(
            "No phone backup (bitchord-backup-*.json) found in {}. Export one on Android BitChord first, or click Select Phone Backup (.json).",
            dir.to_string_lossy()
        ))
    }

    pub fn detect_sync_folders(&self) -> Vec<String> {
        let mut candidates = Vec::new();
        if let Some(home) = dirs::home_dir() {
            #[cfg(windows)]
            let rels = [
                "Google Drive\\My Drive",
                "My Drive",
                "Google Drive",
                "OneDrive",
                "Downloads",
            ];
            #[cfg(not(windows))]
            let rels = [
                "Downloads",
                "Documents",
                "Google Drive/My Drive",
                "My Drive",
                "Google Drive",
                "OneDrive",
                "Dropbox",
                "Nextcloud",
                "Library/Mobile Documents/com~apple~CloudDocs",
            ];
            for rel in rels {
                let p = home.join(rel);
                if p.is_dir() {
                    candidates.push(p.to_string_lossy().into_owned());
                }
            }
            #[cfg(target_os = "macos")]
            {
                let cloud_storage = home.join("Library/CloudStorage");
                if let Ok(entries) = fs::read_dir(&cloud_storage) {
                    for entry in entries.flatten() {
                        let p = entry.path();
                        if p.is_dir() {
                            let my_drive = p.join("My Drive");
                            if my_drive.is_dir() {
                                candidates.push(my_drive.to_string_lossy().into_owned());
                            } else {
                                candidates.push(p.to_string_lossy().into_owned());
                            }
                        }
                    }
                }
            }
        }
        #[cfg(not(windows))]
        if let Some(dl) = dirs::download_dir() {
            if dl.is_dir() {
                candidates.push(dl.to_string_lossy().into_owned());
            }
        }
        #[cfg(windows)]
        for letter in ['G', 'D', 'E'] {
            let drive = std::path::PathBuf::from(format!("{letter}:\\My Drive"));
            if drive.is_dir() {
                candidates.push(drive.to_string_lossy().into_owned());
            }
        }
        candidates.sort();
        candidates.dedup();
        candidates
    }

    pub fn sync_with_folder(&self, folder_path: &str) -> Result<Value, String> {
        let base = std::path::PathBuf::from(folder_path.trim());
        if !base.is_dir() {
            return Err(format!("Folder does not exist: {folder_path}"));
        }

        let _guard = self.stats_lock.lock();
        let mut cfg = self.sync_cfg.lock().clone();
        if cfg.device_id.is_none() {
            cfg.device_id = Some(uuid::Uuid::new_v4().to_string());
            save_drive_cfg(&cfg);
            *self.sync_cfg.lock() = cfg.clone();
        }
        let dev_id = cfg.device_id.clone().unwrap();
        let dev_name = cfg.device_name.clone();
        let now = now_ms();

        // 1. Export this PC's monthly buckets into `<folder>/BitChord-Sync/<device_id>/`
        let sync_root = base.join("BitChord-Sync");
        let own_sync_dir = sync_root.join(&dev_id);
        fs::create_dir_all(&own_sync_dir).map_err(|e| format!("Failed creating sync folder: {e}"))?;
        let own_buckets = read_all_own_buckets();
        let mut exported_months = 0usize;
        let mut month_hashes = HashMap::new();
        for b in &own_buckets {
            if let Ok(bytes) = serde_json::to_vec_pretty(b) {
                let hash = hex::encode(Sha256::digest(&bytes));
                let _ = atomic_write(&own_sync_dir.join(format!("{}.json", b.month)), &bytes);
                month_hashes.insert(b.month.clone(), hash);
                exported_months += 1;
            }
        }
        let manifest = DeviceManifest {
            schema: 1,
            device_id: dev_id.clone(),
            name: dev_name,
            owner_install: cfg.install_id.clone(),
            updated_at: now,
            version_name: desktop_version_name(),
            months: month_hashes,
            settings: HashMap::new(),
        };
        if let Ok(m_bytes) = serde_json::to_vec_pretty(&manifest) {
            let _ = atomic_write(&own_sync_dir.join("manifest.json"), &m_bytes);
        }

        // 2. Import other devices inside `<folder>/BitChord-Sync/<other_id>/`
        let mut imported_months = 0usize;
        if let Ok(entries) = fs::read_dir(&sync_root) {
            for entry in entries.flatten() {
                let path = entry.path();
                if !path.is_dir() {
                    continue;
                }
                let Some(folder_name) = path.file_name().and_then(|n| n.to_str()) else {
                    continue;
                };
                if folder_name == dev_id {
                    continue;
                }
                let peer_manifest = fs::read(path.join("manifest.json"))
                    .ok()
                    .and_then(|b| serde_json::from_slice::<DeviceManifest>(&b).ok());
                let peer_name = peer_manifest
                    .as_ref()
                    .map(|m| m.name.clone())
                    .filter(|n| !n.is_empty())
                    .unwrap_or_else(|| folder_name.to_string());
                let updated = peer_manifest.as_ref().map(|m| m.updated_at).unwrap_or(now);
                touch_peer(folder_name, &peer_name, updated);
                if let Ok(files) = fs::read_dir(&path) {
                    for f in files.flatten() {
                        let fp = f.path();
                        if fp.file_name().and_then(|n| n.to_str()) == Some("manifest.json")
                            || fp.extension().and_then(|e| e.to_str()) != Some("json")
                        {
                            continue;
                        }
                        if let Ok(raw) = fs::read(&fp) {
                            if let Ok(bucket) = serde_json::from_slice::<StoredBucket>(&raw) {
                                let hash = hex::encode(Sha256::digest(&raw));
                                put_peer_month(folder_name, &peer_name, updated, &bucket.month, &raw, &hash);
                                imported_months += 1;
                            }
                        }
                    }
                }
            }
        }

        // 3. Also auto-merge any `bitchord-backup*.json` placed directly in `<folder>`
        let mut backup_files = 0usize;
        if let Ok(entries) = fs::read_dir(&base) {
            for entry in entries.flatten() {
                let p = entry.path();
                if !p.is_file() {
                    continue;
                }
                let name_lower = p
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("")
                    .to_ascii_lowercase();
                if name_lower.starts_with("bitchord-backup") && name_lower.ends_with(".json") {
                    if let Ok(raw) = fs::read_to_string(&p) {
                        if let Ok(file) = serde_json::from_str::<BackupFile>(&raw) {
                            if file.app == "bitchord" && !is_desktop_backup_version(&file.version_name) {
                                let peer_id = "android-backup";
                                let label = format!(
                                    "Android Phone ({})",
                                    if file.version_name.is_empty() { "Backup" } else { &file.version_name }
                                );
                                touch_peer(peer_id, &label, now);
                                for b in &file.listening {
                                    if let Ok(bytes) = serde_json::to_vec(b) {
                                        let hash = hex::encode(Sha256::digest(&bytes));
                                        put_peer_month(peer_id, &label, now, &b.month, &bytes, &hash);
                                        imported_months += 1;
                                    }
                                }
                                backup_files += 1;
                            }
                        }
                    }
                }
            }
        }

        let now = now_ms();
        {
            let mut c = self.sync_cfg.lock();
            c.sync_folder = Some(base.to_string_lossy().into_owned());
            c.last_folder_sync_at = now;
            if c.last_sync_at == 0 {
                c.last_sync_at = now;
            }
            save_drive_cfg(&c);
        }

        Ok(json!({
            "exportedMonths": exported_months,
            "importedMonths": imported_months,
            "backupFiles": backup_files,
            "syncPath": sync_root.to_string_lossy().into_owned(),
            "state": self.drive_state(),
        }))
    }

    pub async fn maybe_run_scheduled_sync(&self, app: &AppHandle) {
        let cfg = self.sync_cfg.lock().clone();
        let interval_ms: Option<i64> = match cfg.frequency.as_str() {
            "DAILY" => Some(24 * 60 * 60 * 1000),
            "WEEKLY" => Some(7 * 24 * 60 * 60 * 1000),
            "MONTHLY" => Some(30 * 24 * 60 * 60 * 1000),
            _ => None,
        };
        let Some(interval) = interval_ms else {
            return;
        };
        let now = now_ms();

        if cfg.account.is_some()
            && !cfg.needs_sign_in
            && self.resolve_oauth_creds(&cfg).is_some()
            && (now - cfg.last_sync_at) >= interval
        {
            let _ = self.sync_now(app, true).await;
        }

        if let Some(folder) = cfg.sync_folder.as_deref() {
            if std::path::Path::new(folder).is_dir() && (now - cfg.last_folder_sync_at) >= interval {
                if self.sync_with_folder(folder).is_ok() {
                    let _ = app.emit("drive:state", self.drive_state());
                }
            }
        }
    }

    // ── Google Drive ReplaySync ─────────────────────────────────────────────

    pub fn drive_state(&self) -> Value {
        let cfg = self.sync_cfg.lock().clone();
        let has_oauth = self.resolve_oauth_creds(&cfg).is_some();
        json!({
            "config": cfg,
            "hasOAuthClient": has_oauth,
            "peers": if cfg.include_peer_stats { list_peers() } else { Vec::new() },
        })
    }

    pub fn set_drive_options(
        &self,
        frequency: Option<String>,
        device_name: Option<String>,
        custom_client_id: Option<String>,
        custom_client_secret: Option<String>,
        scope_mode: Option<String>,
        sync_folder: Option<String>,
        include_peer_stats: Option<bool>,
    ) -> Value {
        {
            let mut cfg = self.sync_cfg.lock();
            if let Some(f) = frequency {
                cfg.frequency = f;
            }
            if let Some(name) = device_name {
                let t = name.trim();
                if !t.is_empty() {
                    cfg.device_name = t.chars().take(60).collect();
                }
            }
            if let Some(cid) = custom_client_id {
                let t: String = cid.split_whitespace().collect();
                cfg.custom_client_id = if t.is_empty() { None } else { Some(t) };
            }
            if let Some(sec) = custom_client_secret {
                let t: String = sec.split_whitespace().collect();
                cfg.custom_client_secret = if t.is_empty() { None } else { Some(t) };
            }
            if let Some(mode) = scope_mode {
                if (mode == "appdata" || mode == "drivefile") && cfg.scope_mode != mode {
                    if cfg.account.is_some() {
                        cfg.needs_sign_in = true;
                    }
                    cfg.scope_mode = mode;
                }
            }
            if let Some(folder) = sync_folder {
                let t = folder.trim().to_string();
                cfg.sync_folder = if t.is_empty() { None } else { Some(t) };
            }
            if let Some(inc) = include_peer_stats {
                cfg.include_peer_stats = inc;
            }
            save_drive_cfg(&cfg);
        }
        self.drive_state()
    }

    pub fn disconnect_drive(&self) -> Value {
        delete_secret("drive-oauth");
        let _ = fs::remove_dir_all(listening_peers_dir());
        let _ = fs::create_dir_all(listening_peers_dir());
        {
            let mut cfg = self.sync_cfg.lock();
            cfg.account = None;
            cfg.account_name = None;
            cfg.last_error = None;
            cfg.needs_sign_in = false;
            cfg.adopted_manifest_at = None;
            cfg.forked_to = None;
            save_drive_cfg(&cfg);
        }
        self.drive_state()
    }

    fn resolve_oauth_creds(&self, cfg: &DriveSyncConfig) -> Option<(String, String)> {
        let id = cfg
            .custom_client_id
            .as_deref()
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string())
            .or_else(|| option_env!("BITCHORD_GOOGLE_CLIENT_ID").map(|s| s.to_string()).filter(|s| !s.is_empty()))
            .or_else(|| std::env::var("BITCHORD_GOOGLE_CLIENT_ID").ok().filter(|s| !s.is_empty()))?;
        let secret = cfg
            .custom_client_secret
            .as_deref()
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string())
            .or_else(|| option_env!("BITCHORD_GOOGLE_CLIENT_SECRET").map(|s| s.to_string()).filter(|s| !s.is_empty()))
            .or_else(|| std::env::var("BITCHORD_GOOGLE_CLIENT_SECRET").ok().filter(|s| !s.is_empty()))
            .unwrap_or_default();
        Some((id, secret))
    }

    pub fn set_linked_google_account(&self, app: &AppHandle, email: Option<String>, name: Option<String>) {
        let changed = {
            let mut cfg = self.sync_cfg.lock();
            if cfg.linked_email == email && cfg.linked_name == name {
                false
            } else {
                cfg.linked_email = email;
                if name.is_some() {
                    cfg.linked_name = name;
                }
                save_drive_cfg(&cfg);
                true
            }
        };
        if changed {
            let _ = app.emit("drive:state", self.drive_state());
        }
    }

    pub fn linked_email(&self) -> Option<String> {
        let cfg = self.sync_cfg.lock();
        cfg.account.clone().or_else(|| cfg.linked_email.clone())
    }

    pub fn should_auto_connect_drive(&self) -> bool {
        let cfg = self.sync_cfg.lock().clone();
        self.resolve_oauth_creds(&cfg).is_some() && (cfg.account.is_none() || cfg.needs_sign_in)
    }

    pub async fn connect_drive_oauth(&self, app: &AppHandle) -> Result<Value, String> {
        let cfg_snap = self.sync_cfg.lock().clone();
        let (client_id, client_secret) = self.resolve_oauth_creds(&cfg_snap).ok_or_else(|| {
            "Set a Google Desktop OAuth Client ID under Settings > Backup and Restore (or build with BITCHORD_GOOGLE_CLIENT_ID)".to_string()
        })?;

        {
            let mut cfg = self.sync_cfg.lock();
            cfg.last_error = None;
            save_drive_cfg(&cfg);
        }

        let listener = TcpListener::bind("127.0.0.1:0").map_err(|e| format!("Failed binding OAuth loopback: {e}"))?;
        let port = listener.local_addr().map_err(|e| e.to_string())?.port();
        let redirect_uri = format!("http://127.0.0.1:{port}/callback");

        let mut verifier_bytes = [0u8; 32];
        OsRng.fill_bytes(&mut verifier_bytes);
        let verifier = URL_SAFE_NO_PAD.encode(verifier_bytes);
        let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
        let auth_url = build_google_oauth_url(
            &client_id,
            &redirect_uri,
            &cfg_snap.scope_mode,
            &challenge,
            cfg_snap.account.as_deref().or(cfg_snap.linked_email.as_deref()),
        );

        open_external_url_in_browser(auth_url.as_str())?;

        let code = tokio::task::spawn_blocking(move || wait_for_oauth_code(listener))
            .await
            .map_err(|e| format!("OAuth wait failed: {e}"))??;

        let mut form = vec![
            ("code", code),
            ("client_id", client_id.clone()),
            ("redirect_uri", redirect_uri),
            ("grant_type", "authorization_code".to_string()),
            ("code_verifier", verifier),
        ];
        if !client_secret.is_empty() {
            form.push(("client_secret", client_secret.clone()));
        }

        let tok_resp = self
            .http
            .post("https://oauth2.googleapis.com/token")
            .form(&form)
            .send()
            .await
            .map_err(|e| format!("Token exchange failed: {e}"))?;
        let tok_json: Value = tok_resp.json().await.map_err(|e| e.to_string())?;
        let access_token = tok_json
            .get("access_token")
            .and_then(|v| v.as_str())
            .ok_or_else(|| {
                let desc = tok_json
                    .get("error_description")
                    .and_then(|v| v.as_str())
                    .or_else(|| tok_json.get("error").and_then(|v| v.as_str()))
                    .unwrap_or("Google did not return an access token");
                if desc.to_ascii_lowercase().contains("client_secret") {
                    format!("{desc} — Copy the Client secret from your Google Cloud Console Desktop OAuth client and paste it beside the Client ID.")
                } else {
                    desc.to_string()
                }
            })?
            .to_string();
        let refresh_token = tok_json
            .get("refresh_token")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let expires_in = tok_json.get("expires_in").and_then(|v| v.as_i64()).unwrap_or(3600);

        let secrets = DriveSecrets {
            refresh_token,
            access_token: Some(access_token.clone()),
            expires_at_ms: now_ms() + expires_in * 1000,
            client_id,
            client_secret,
            scope_mode: cfg_snap.scope_mode.clone(),
        };
        write_secret_json("drive-oauth", &secrets).map_err(|e| e.to_string())?;

        // Fetch profile email & display name
        let prof_resp = self
            .http
            .get("https://www.googleapis.com/drive/v3/about?fields=user(emailAddress,displayName)")
            .bearer_auth(&access_token)
            .send()
            .await
            .map_err(|e| format!("Drive profile error: {e}"))?;
        let prof_json: Value = prof_resp.json().await.map_err(|e| e.to_string())?;
        let mut email = prof_json
            .pointer("/user/emailAddress")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());
        let mut name = prof_json
            .pointer("/user/displayName")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());
        if email.is_none() {
            if let Ok(ui_resp) = self
                .http
                .get("https://www.googleapis.com/oauth2/v3/userinfo")
                .bearer_auth(&access_token)
                .send()
                .await
            {
                if let Ok(ui_json) = ui_resp.json::<Value>().await {
                    email = ui_json.get("email").and_then(|v| v.as_str()).map(|s| s.to_string());
                    if name.is_none() {
                        name = ui_json.get("name").and_then(|v| v.as_str()).map(|s| s.to_string());
                    }
                }
            }
        }

        {
            let mut cfg = self.sync_cfg.lock();
            cfg.account = email.clone();
            if email.is_some() {
                cfg.linked_email = email.clone();
            }
            cfg.account_name = name.clone();
            if name.is_some() {
                cfg.linked_name = name;
            }
            cfg.needs_sign_in = false;
            cfg.last_error = None;
            save_drive_cfg(&cfg);
        }

        let devices = self.list_remote_devices(&access_token, &cfg_snap.scope_mode).await.unwrap_or_default();
        if self.sync_cfg.lock().device_id.is_none() && devices.is_empty() {
            let mut cfg = self.sync_cfg.lock();
            cfg.device_id = Some(uuid::Uuid::new_v4().to_string());
            save_drive_cfg(&cfg);
        }

        let _ = app.emit("drive:state", self.drive_state());
        let yt_service = &app.state::<crate::AppState>().yt;
        if !yt_service.is_signed_in() {
            let _ = yt_service.open_sign_in(app, false, email);
        }
        Ok(json!({ "state": self.drive_state(), "devices": devices }))
    }

    async fn valid_token(&self) -> Result<(String, String), String> {
        let mut sec = read_secret_json::<DriveSecrets>("drive-oauth")
            .ok_or_else(|| "Google Drive is not connected".to_string())?;
        if let Some(tok) = sec.access_token.as_ref() {
            if now_ms() < sec.expires_at_ms - 60_000 {
                return Ok((tok.clone(), sec.scope_mode));
            }
        }
        if sec.refresh_token.is_empty() {
            self.sync_cfg.lock().needs_sign_in = true;
            return Err("Sign in to Google Drive again to continue".to_string());
        }
        let mut form = vec![
            ("refresh_token", sec.refresh_token.clone()),
            ("client_id", sec.client_id.clone()),
            ("grant_type", "refresh_token".to_string()),
        ];
        if !sec.client_secret.is_empty() {
            form.push(("client_secret", sec.client_secret.clone()));
        }
        let resp = self
            .http
            .post("https://oauth2.googleapis.com/token")
            .form(&form)
            .send()
            .await
            .map_err(|e| format!("Token refresh failed: {e}"))?;
        let val: Value = resp.json().await.map_err(|e| e.to_string())?;
        let Some(tok) = val.get("access_token").and_then(|v| v.as_str()) else {
            self.sync_cfg.lock().needs_sign_in = true;
            return Err("Google Drive authorization expired; sign in again".to_string());
        };
        let exp = val.get("expires_in").and_then(|v| v.as_i64()).unwrap_or(3600);
        sec.access_token = Some(tok.to_string());
        sec.expires_at_ms = now_ms() + exp * 1000;
        let _ = write_secret_json("drive-oauth", &sec);
        Ok((tok.to_string(), sec.scope_mode))
    }

    pub async fn sync_now(&self, app: &AppHandle, push: bool) -> Result<Value, String> {
        let _guard = self.sync_mutex.lock().await;
        let (token, scope_mode) = self.valid_token().await?;

        let mut cfg = self.sync_cfg.lock().clone();
        if cfg.device_id.is_none() {
            cfg.device_id = Some(uuid::Uuid::new_v4().to_string());
            save_drive_cfg(&cfg);
        }
        let mut my_id = cfg.device_id.clone().unwrap();

        let _ = app.emit("drive:progress", json!({ "step": "preparing" }));
        let mut files = self.drive_list_all(&token, &scope_mode).await?;

        // Check supersession (another install restored as this device)
        if let Some(own_manifest_file) = files
            .iter()
            .find(|f| f.app_properties.as_ref().and_then(|p| p.get("kind")).map(|s| s.as_str()) == Some("device")
                && f.app_properties.as_ref().and_then(|p| p.get("deviceId")).map(|s| s.as_str()) == Some(my_id.as_str()))
        {
            if let Ok(manifest_bytes) = self.drive_download(&token, &own_manifest_file.id).await {
                if let Ok(manifest) = serde_json::from_slice::<DeviceManifest>(&gunzip(&manifest_bytes).unwrap_or_default()) {
                    if !manifest.owner_install.is_empty()
                        && manifest.owner_install != cfg.install_id
                        && own_manifest_file.modified_time.as_deref() != cfg.adopted_manifest_at.as_deref()
                    {
                        let forked_name = format!("{} (2)", cfg.device_name);
                        my_id = uuid::Uuid::new_v4().to_string();
                        cfg.device_id = Some(my_id.clone());
                        cfg.device_name = forked_name.clone();
                        cfg.adopted_manifest_at = None;
                        cfg.forked_to = Some(forked_name);
                        save_drive_cfg(&cfg);
                    }
                }
            }
        }

        let mut uploaded = 0usize;
        if push {
            let own_buckets = read_all_own_buckets();
            let mut hashes = HashMap::new();
            let mut bytes_map = HashMap::new();
            for b in &own_buckets {
                let raw = serde_json::to_vec(b).map_err(|e| e.to_string())?;
                let h = hex::encode(Sha256::digest(&raw));
                hashes.insert(b.month.clone(), h);
                bytes_map.insert(b.month.clone(), raw);
            }

            let remote_own: HashMap<String, &DriveFile> = files
                .iter()
                .filter(|f| {
                    f.app_properties.as_ref().and_then(|p| p.get("kind")).map(|s| s.as_str()) == Some("replay")
                        && f.app_properties.as_ref().and_then(|p| p.get("deviceId")).map(|s| s.as_str()) == Some(my_id.as_str())
                })
                .filter_map(|f| {
                    f.app_properties
                        .as_ref()
                        .and_then(|p| p.get("month"))
                        .map(|m| (m.clone(), f))
                })
                .collect();

            let to_upload: Vec<String> = hashes
                .iter()
                .filter(|(m, h)| {
                    synced_hash(m).as_deref() != Some(h.as_str()) || !remote_own.contains_key(*m)
                })
                .map(|(m, _)| m.clone())
                .collect();

            let total = to_upload.len();
            for (idx, month) in to_upload.iter().enumerate() {
                let _ = app.emit("drive:progress", json!({ "step": "uploading", "done": idx, "total": total }));
                let raw = bytes_map.get(month).unwrap();
                let gz = gzip(raw)?;
                let mut props = HashMap::new();
                props.insert("kind".to_string(), "replay".to_string());
                props.insert("deviceId".to_string(), my_id.clone());
                props.insert("month".to_string(), month.clone());
                let existing_id = remote_own.get(month).map(|f| f.id.as_str());
                self.drive_put(
                    &token,
                    &scope_mode,
                    &format!("replay-{my_id}-{month}.json.gz"),
                    &gz,
                    &props,
                    existing_id,
                )
                .await?;
                write_synced(month, raw);
                uploaded += 1;
            }

            // Write device manifest last
            let manifest = DeviceManifest {
                schema: 1,
                device_id: my_id.clone(),
                name: cfg.device_name.clone(),
                owner_install: cfg.install_id.clone(),
                updated_at: now_ms(),
                version_name: desktop_version_name(),
                months: hashes,
                settings: HashMap::new(),
            };
            let manifest_bytes = serde_json::to_vec(&manifest).map_err(|e| e.to_string())?;
            let gz = gzip(&manifest_bytes)?;
            let mut props = HashMap::new();
            props.insert("kind".to_string(), "device".to_string());
            props.insert("deviceId".to_string(), my_id.clone());
            let existing_manifest_id = files
                .iter()
                .find(|f| {
                    f.app_properties.as_ref().and_then(|p| p.get("kind")).map(|s| s.as_str()) == Some("device")
                        && f.app_properties.as_ref().and_then(|p| p.get("deviceId")).map(|s| s.as_str())
                            == Some(my_id.as_str())
                })
                .map(|f| f.id.as_str());
            let written = self
                .drive_put(
                    &token,
                    &scope_mode,
                    &format!("device-{my_id}.json.gz"),
                    &gz,
                    &props,
                    existing_manifest_id,
                )
                .await?;
            cfg.adopted_manifest_at = written.modified_time;
            cfg.last_sync_at = now_ms();
            files = self.drive_list_all(&token, &scope_mode).await?;
        }

        // Keep Desktop PC-only unless user explicitly opted into downloading peers into Windows Replay.
        let devices = self.parse_remote_devices(&token, &files).await;
        let mut downloaded = 0usize;
        if cfg.include_peer_stats {
            let held_peers: HashMap<String, PeerIndex> = list_peers().into_iter().map(|p| (p.device_id.clone(), p)).collect();

            for (id, _) in &held_peers {
                if (id == &my_id || !devices.iter().any(|d| &d.device_id == id)) && id != "android-backup" {
                    let _ = fs::remove_dir_all(listening_peers_dir().join(id));
                }
            }

            for dev in &devices {
                if dev.device_id == my_id {
                    continue;
                }
                let dev_files: HashMap<String, &DriveFile> = files
                    .iter()
                    .filter(|f| {
                        f.app_properties.as_ref().and_then(|p| p.get("kind")).map(|s| s.as_str()) == Some("replay")
                            && f.app_properties.as_ref().and_then(|p| p.get("deviceId")).map(|s| s.as_str())
                                == Some(dev.device_id.as_str())
                    })
                    .filter_map(|f| {
                        f.app_properties
                            .as_ref()
                            .and_then(|p| p.get("month"))
                            .map(|m| (m.clone(), f))
                    })
                    .collect();

                let held = held_peers.get(&dev.device_id);
                let to_dl: Vec<String> = dev
                    .manifest
                    .months
                    .keys()
                    .filter(|m| dev_files.contains_key(*m))
                    .filter(|m| {
                        let remote_md5 = dev_files.get(*m).and_then(|f| f.md5.as_deref());
                        let held_md5 = held.and_then(|h| h.months.get(*m)).map(|s| s.as_str());
                        held_md5.is_none() || held_md5 != remote_md5
                    })
                    .cloned()
                    .collect();

                touch_peer(&dev.device_id, &dev.name, dev.updated_at);
                for (idx, month) in to_dl.iter().enumerate() {
                    let _ = app.emit(
                        "drive:progress",
                        json!({ "step": "downloading", "device": dev.name, "done": idx, "total": to_dl.len() }),
                    );
                    let df = dev_files.get(month).unwrap();
                    let gz = self.drive_download(&token, &df.id).await?;
                    let raw = gunzip(&gz)?;
                    if serde_json::from_slice::<StoredBucket>(&raw).is_ok() {
                        put_peer_month(
                            &dev.device_id,
                            &dev.name,
                            dev.updated_at,
                            month,
                            &raw,
                            df.md5.as_deref().unwrap_or(""),
                        );
                        downloaded += 1;
                    }
                }
            }
        }

        cfg.last_error = None;
        save_drive_cfg(&cfg);
        *self.sync_cfg.lock() = cfg;
        let _ = app.emit("drive:progress", json!({ "step": "idle" }));
        let _ = app.emit("drive:state", self.drive_state());

        Ok(json!({
            "uploaded": uploaded,
            "downloaded": downloaded,
            "devices": devices,
            "state": self.drive_state(),
        }))
    }

    pub async fn list_devices_command(&self) -> Result<Vec<RemoteDevice>, String> {
        let (token, scope_mode) = self.valid_token().await?;
        self.list_remote_devices(&token, &scope_mode).await
    }

    async fn list_remote_devices(&self, token: &str, scope_mode: &str) -> Result<Vec<RemoteDevice>, String> {
        let files = self.drive_list_all(token, scope_mode).await?;
        Ok(self.parse_remote_devices(token, &files).await)
    }

    async fn parse_remote_devices(&self, token: &str, files: &[DriveFile]) -> Vec<RemoteDevice> {
        let mut out = Vec::new();
        for f in files {
            if f.app_properties.as_ref().and_then(|p| p.get("kind")).map(|s| s.as_str()) != Some("device") {
                continue;
            }
            let Some(dev_id) = f.app_properties.as_ref().and_then(|p| p.get("deviceId")) else {
                continue;
            };
            if let Ok(gz) = self.drive_download(token, &f.id).await {
                if let Ok(raw) = gunzip(&gz) {
                    if let Ok(manifest) = serde_json::from_slice::<DeviceManifest>(&raw) {
                        let month_files: Vec<&DriveFile> = files
                            .iter()
                            .filter(|mf| {
                                mf.app_properties.as_ref().and_then(|p| p.get("kind")).map(|s| s.as_str())
                                    == Some("replay")
                                    && mf
                                        .app_properties
                                        .as_ref()
                                        .and_then(|p| p.get("deviceId"))
                                        .map(|s| s.as_str())
                                        == Some(dev_id.as_str())
                            })
                            .collect();
                        let size_bytes: i64 = month_files
                            .iter()
                            .filter_map(|mf| mf.size.as_deref().and_then(|s| s.parse::<i64>().ok()))
                            .sum::<i64>()
                            + f.size.as_deref().and_then(|s| s.parse::<i64>().ok()).unwrap_or(0);
                        out.push(RemoteDevice {
                            device_id: dev_id.clone(),
                            name: manifest.name.clone(),
                            updated_at: manifest.updated_at,
                            months: manifest.months.len(),
                            size_bytes,
                            manifest,
                        });
                    }
                }
            }
        }
        out.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
        out
    }

    async fn drive_list_all(&self, token: &str, scope_mode: &str) -> Result<Vec<DriveFile>, String> {
        let mut files = Vec::new();
        let mut page_token: Option<String> = None;
        let spaces = if scope_mode == "drivefile" { "drive" } else { "appDataFolder" };
        loop {
            let mut url = Url::parse("https://www.googleapis.com/drive/v3/files").unwrap();
            {
                let mut q = url.query_pairs_mut();
                q.append_pair("spaces", spaces);
                q.append_pair("q", "trashed = false");
                q.append_pair("fields", "nextPageToken,files(id,name,md5Checksum,modifiedTime,size,appProperties)");
                q.append_pair("pageSize", "1000");
                if let Some(pt) = &page_token {
                    q.append_pair("pageToken", pt);
                }
            }
            let resp = self
                .http
                .get(url)
                .bearer_auth(token)
                .send()
                .await
                .map_err(|e| format!("Drive list failed: {e}"))?;
            if resp.status().as_u16() == 401 {
                return Err("Google Drive refused the sign-in (401) — reconnect Gmail.".to_string());
            }
            if !resp.status().is_success() {
                let status = resp.status().as_u16();
                let err_val = resp.json::<Value>().await.unwrap_or_default();
                let msg = err_val
                    .pointer("/error/message")
                    .and_then(|v| v.as_str())
                    .unwrap_or("Google Drive API error");
                return Err(format!("Google Drive error ({status}): {msg}"));
            }
            let val: Value = resp.json().await.map_err(|e| e.to_string())?;
            if let Some(arr) = val.get("files").and_then(|v| v.as_array()) {
                for item in arr {
                    if let Ok(df) = serde_json::from_value::<DriveFile>(item.clone()) {
                        files.push(df);
                    }
                }
            }
            page_token = val
                .get("nextPageToken")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
            if page_token.is_none() {
                break;
            }
        }
        Ok(files)
    }

    async fn drive_download(&self, token: &str, file_id: &str) -> Result<Vec<u8>, String> {
        let url = format!("https://www.googleapis.com/drive/v3/files/{file_id}?alt=media");
        let resp = self
            .http
            .get(url)
            .bearer_auth(token)
            .send()
            .await
            .map_err(|e| format!("Drive download failed: {e}"))?;
        if !resp.status().is_success() {
            return Err(format!("Drive download HTTP {}", resp.status().as_u16()));
        }
        resp.bytes().await.map(|b| b.to_vec()).map_err(|e| e.to_string())
    }

    async fn drive_put(
        &self,
        token: &str,
        scope_mode: &str,
        name: &str,
        bytes: &[u8],
        props: &HashMap<String, String>,
        existing_id: Option<&str>,
    ) -> Result<DriveFile, String> {
        let mut meta = json!({
            "name": name,
            "mimeType": "application/gzip",
            "appProperties": props,
        });
        if existing_id.is_none() && scope_mode != "drivefile" {
            meta["parents"] = json!(["appDataFolder"]);
        }

        let boundary = format!("bitchord_{}", uuid::Uuid::new_v4().simple());
        let mut body = Vec::new();
        body.extend_from_slice(format!("--{boundary}\r\nContent-Type: application/json; charset=UTF-8\r\n\r\n").as_bytes());
        body.extend_from_slice(meta.to_string().as_bytes());
        body.extend_from_slice(format!("\r\n--{boundary}\r\nContent-Type: application/gzip\r\n\r\n").as_bytes());
        body.extend_from_slice(bytes);
        body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());

        let base = match existing_id {
            Some(id) => format!("https://www.googleapis.com/upload/drive/v3/files/{id}"),
            None => "https://www.googleapis.com/upload/drive/v3/files".to_string(),
        };
        let url = format!(
            "{base}?uploadType=multipart&fields=id,name,md5Checksum,modifiedTime,size,appProperties"
        );
        let method = if existing_id.is_some() {
            reqwest::Method::PATCH
        } else {
            reqwest::Method::POST
        };
        let resp = self
            .http
            .request(method, url)
            .bearer_auth(token)
            .header("Content-Type", format!("multipart/related; boundary={boundary}"))
            .body(body)
            .send()
            .await
            .map_err(|e| format!("Drive upload failed: {e}"))?;
        if !resp.status().is_success() {
            return Err(format!("Drive upload HTTP {}", resp.status().as_u16()));
        }
        resp.json::<DriveFile>().await.map_err(|e| e.to_string())
    }
}

fn build_google_oauth_url(
    client_id: &str,
    redirect_uri: &str,
    scope_mode: &str,
    code_challenge: &str,
    login_hint: Option<&str>,
) -> Url {
    let drive_scope = if scope_mode == "drivefile" {
        "https://www.googleapis.com/auth/drive.file"
    } else {
        "https://www.googleapis.com/auth/drive.appdata"
    };
    let scope = format!("openid email profile {drive_scope}");
    let mut auth_url = Url::parse("https://accounts.google.com/o/oauth2/v2/auth").unwrap();
    {
        let mut pairs = auth_url.query_pairs_mut();
        pairs
            .append_pair("client_id", client_id)
            .append_pair("redirect_uri", redirect_uri)
            .append_pair("response_type", "code")
            .append_pair("scope", &scope)
            .append_pair("code_challenge", code_challenge)
            .append_pair("code_challenge_method", "S256")
            .append_pair("access_type", "offline")
            .append_pair("prompt", "consent");
        if let Some(hint) = login_hint {
            if !hint.is_empty() {
                pairs.append_pair("login_hint", hint);
            }
        }
    }
    auth_url
}

pub fn open_external_url_in_browser(url: &str) -> Result<(), String> {
    let parsed = Url::parse(url).map_err(|e| format!("Invalid URL: {e}"))?;
    if !matches!(parsed.scheme(), "https" | "http") {
        return Err("Only http/https URLs are allowed".to_string());
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows::core::PCWSTR;
        use windows::Win32::UI::Shell::ShellExecuteW;
        use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

        let op: Vec<u16> = "open\0".encode_utf16().collect();
        // Native ShellExecuteW launches the full URL directly without cmd.exe interpreting `&` in query params.
        let target: Vec<u16> = std::ffi::OsStr::new(parsed.as_str())
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let res = unsafe {
            ShellExecuteW(
                None,
                PCWSTR(op.as_ptr()),
                PCWSTR(target.as_ptr()),
                PCWSTR::null(),
                PCWSTR::null(),
                SW_SHOWNORMAL,
            )
        };
        if (res.0 as isize) <= 32 {
            return Err(format!("Failed opening default browser (error code {})", res.0 as isize));
        }
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg(parsed.as_str())
            .spawn()
            .map_err(|e| format!("Failed opening default browser: {e}"))?;
    }
    #[cfg(all(not(windows), not(target_os = "macos")))]
    {
        use std::process::{Command, Stdio};
        let url_str = parsed.as_str();
        let launched = Command::new("xdg-open")
            .arg(url_str)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .or_else(|_| {
                Command::new("gio")
                    .args(["open", url_str])
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn()
            });
        if let Err(e) = launched {
            return Err(format!("Failed opening default browser: {e}"));
        }
    }
    Ok(())
}

fn wait_for_oauth_code(listener: TcpListener) -> Result<String, String> {
    listener.set_nonblocking(true).ok();
    let deadline = std::time::Instant::now() + Duration::from_secs(180);

    loop {
        match listener.accept() {
            Ok((mut stream, _)) => {
                stream.set_nonblocking(false).ok();
                let mut buf = [0u8; 4096];
                let n = stream.read(&mut buf).map_err(|e| e.to_string())?;
                let req = String::from_utf8_lossy(&buf[..n]);
                let first_line = req.lines().next().unwrap_or("");
                let path = first_line.split_whitespace().nth(1).unwrap_or("/");
                let parsed = Url::parse(&format!("http://127.0.0.1{path}")).map_err(|e| e.to_string())?;

                if parsed.path() != "/callback" {
                    let resp = "HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n";
                    let _ = stream.write_all(resp.as_bytes());
                    continue;
                }

                let code = parsed
                    .query_pairs()
                    .find(|(k, _)| k == "code")
                    .map(|(_, v)| v.to_string());
                let err_code = parsed
                    .query_pairs()
                    .find(|(k, _)| k == "error")
                    .map(|(_, v)| v.to_string());
                let err_desc = parsed
                    .query_pairs()
                    .find(|(k, _)| k == "error_description")
                    .map(|(_, v)| v.to_string());

                let (html, result) = if let Some(c) = code {
                    (
                        "<html><body style='font-family:system-ui;background:#111;color:#fff;display:grid;place-items:center;height:100vh'><div><h2>BitChord Connected</h2><p>You can close this tab and return to BitChord.</p></div></body></html>".to_string(),
                        Ok(c),
                    )
                } else {
                    let detail = match (err_code.as_deref(), err_desc.as_deref()) {
                        (Some("access_denied"), _) => {
                            "Access denied by Google. In Google Cloud Console -> OAuth consent screen -> Audience / Test users, add your Gmail under Test users and try again.".to_string()
                        }
                        (Some(e), Some(d)) => format!("Google sign-in error ({e}): {d}"),
                        (Some(e), None) => format!("Google sign-in error: {e}"),
                        _ => "Google sign-in did not return an authorization code".to_string(),
                    };
                    (
                        format!("<html><body style='font-family:system-ui;background:#111;color:#fff;display:grid;place-items:center;height:100vh'><div style='max-width:520px;padding:24px'><h2>Google Sign-in Incomplete</h2><p>{detail}</p><p>Return to BitChord to adjust settings and retry.</p></div></body></html>"),
                        Err(detail),
                    )
                };
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{html}",
                    html.len()
                );
                let _ = stream.write_all(resp.as_bytes());
                let _ = stream.flush();
                return result;
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                if std::time::Instant::now() >= deadline {
                    return Err("Timed out waiting for Google sign-in callback in browser (3 minutes)".to_string());
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(e) => return Err(format!("OAuth callback accept failed: {e}")),
        }
    }
}

// ── File Helpers ────────────────────────────────────────────────────────────

fn load_drive_cfg() -> DriveSyncConfig {
    let path = crate::storage::config_dir().join("drive-sync.json");
    if let Ok(bytes) = fs::read(&path) {
        if let Ok(cfg) = serde_json::from_slice(&bytes) {
            return cfg;
        }
    }
    let fresh = DriveSyncConfig::default();
    save_drive_cfg(&fresh);
    fresh
}

fn save_drive_cfg(cfg: &DriveSyncConfig) {
    if let Ok(bytes) = serde_json::to_vec_pretty(cfg) {
        let _ = atomic_write(&crate::storage::config_dir().join("drive-sync.json"), &bytes);
    }
}

fn read_own_bucket(month: &str) -> Option<StoredBucket> {
    let path = listening_dir().join(format!("{month}.json"));
    let bytes = fs::read(path).ok()?;
    serde_json::from_slice(&bytes).ok()
}

fn write_own_bucket(bucket: &StoredBucket) -> anyhow::Result<()> {
    let bytes = serde_json::to_vec(bucket)?;
    atomic_write(&listening_dir().join(format!("{}.json", bucket.month)), &bytes)
}

fn clear_own_buckets() {
    if let Ok(entries) = fs::read_dir(listening_dir()) {
        for e in entries.flatten() {
            if e.path().extension().and_then(|s| s.to_str()) == Some("json") {
                let _ = fs::remove_file(e.path());
            }
        }
    }
}

fn read_all_own_buckets() -> Vec<StoredBucket> {
    let mut out = Vec::new();
    if let Ok(entries) = fs::read_dir(listening_dir()) {
        for e in entries.flatten() {
            if e.path().extension().and_then(|s| s.to_str()) == Some("json") {
                if let Ok(bytes) = fs::read(e.path()) {
                    if let Ok(b) = serde_json::from_slice::<StoredBucket>(&bytes) {
                        out.push(b);
                    }
                }
            }
        }
    }
    out.sort_by(|a, b| a.month.cmp(&b.month));
    out
}

fn list_peers() -> Vec<PeerIndex> {
    let mut out = Vec::new();
    if let Ok(entries) = fs::read_dir(listening_peers_dir()) {
        for e in entries.flatten() {
            if e.path().is_dir() {
                let idx_path = e.path().join("index.json");
                if let Ok(bytes) = fs::read(idx_path) {
                    if let Ok(peer) = serde_json::from_slice::<PeerIndex>(&bytes) {
                        out.push(peer);
                    }
                }
            }
        }
    }
    out
}

fn touch_peer(device_id: &str, name: &str, updated_at: i64) {
    let dir = listening_peers_dir().join(device_id);
    let _ = fs::create_dir_all(&dir);
    let idx_path = dir.join("index.json");
    let mut idx = fs::read(&idx_path)
        .ok()
        .and_then(|b| serde_json::from_slice::<PeerIndex>(&b).ok())
        .unwrap_or(PeerIndex {
            device_id: device_id.to_string(),
            name: name.to_string(),
            updated_at,
            months: HashMap::new(),
        });
    idx.name = name.to_string();
    idx.updated_at = updated_at;
    if let Ok(bytes) = serde_json::to_vec(&idx) {
        let _ = atomic_write(&idx_path, &bytes);
    }
}

fn put_peer_month(device_id: &str, name: &str, updated_at: i64, month: &str, raw: &[u8], md5: &str) {
    let dir = listening_peers_dir().join(device_id);
    let _ = fs::create_dir_all(&dir);
    let _ = atomic_write(&dir.join(format!("{month}.json")), raw);
    let idx_path = dir.join("index.json");
    let mut idx = fs::read(&idx_path)
        .ok()
        .and_then(|b| serde_json::from_slice::<PeerIndex>(&b).ok())
        .unwrap_or(PeerIndex {
            device_id: device_id.to_string(),
            name: name.to_string(),
            updated_at,
            months: HashMap::new(),
        });
    idx.name = name.to_string();
    idx.updated_at = updated_at;
    idx.months.insert(month.to_string(), md5.to_string());
    if let Ok(bytes) = serde_json::to_vec(&idx) {
        let _ = atomic_write(&idx_path, &bytes);
    }
}

fn all_months(include_peers: bool) -> Vec<String> {
    let mut set = HashSet::new();
    if let Ok(entries) = fs::read_dir(listening_dir()) {
        for e in entries.flatten() {
            if let Some(stem) = e.path().file_stem().and_then(|s| s.to_str()) {
                if stem.len() == 7 && stem.as_bytes()[4] == b'-' {
                    set.insert(stem.to_string());
                }
            }
        }
    }
    if include_peers {
        for peer in list_peers() {
            for m in peer.months.keys() {
                set.insert(m.clone());
            }
        }
    }
    let mut v: Vec<String> = set.into_iter().collect();
    v.sort();
    v
}

fn buckets_for_month(month: &str, include_peers: bool) -> Vec<StoredBucket> {
    let mut out = Vec::new();
    if let Some(own) = read_own_bucket(month) {
        out.push(own);
    }
    if include_peers {
        if let Ok(entries) = fs::read_dir(listening_peers_dir()) {
            for e in entries.flatten() {
                if e.path().is_dir() {
                    let p = e.path().join(format!("{month}.json"));
                    if let Ok(bytes) = fs::read(p) {
                        if let Ok(b) = serde_json::from_slice::<StoredBucket>(&bytes) {
                            out.push(b);
                        }
                    }
                }
            }
        }
    }
    out
}

fn subtract_day_stats(
    cur: &HashMap<String, DayStats>,
    prev: Option<&HashMap<String, DayStats>>,
) -> HashMap<String, DayStats> {
    let mut out = HashMap::new();
    for (k, dv) in cur {
        let p = prev.and_then(|m| m.get(k));
        let ms = (dv.ms - p.map(|x| x.ms).unwrap_or(0)).max(0);
        let plays = (dv.plays - p.map(|x| x.plays).unwrap_or(0)).max(0);
        if ms > 0 || plays > 0 {
            out.insert(k.clone(), DayStats { ms, plays });
        }
    }
    out
}

fn subtract_bucket(current: &StoredBucket, prev: Option<&StoredBucket>) -> Option<StoredBucket> {
    let tracks: Vec<TrackEntry> = current
        .tracks
        .iter()
        .filter_map(|t| {
            let p = prev.and_then(|pb| pb.tracks.iter().find(|x| x.id == t.id));
            let ms = (t.ms - p.map(|x| x.ms).unwrap_or(0)).max(0);
            let plays = (t.plays - p.map(|x| x.plays).unwrap_or(0)).max(0);
            if ms == 0 && plays == 0 {
                return None;
            }
            Some(TrackEntry {
                id: t.id.clone(),
                title: t.title.clone(),
                artist: t.artist.clone(),
                album: t.album.clone(),
                album_id: t.album_id.clone(),
                artist_id: t.artist_id.clone(),
                art: t.art.clone(),
                ms,
                plays,
                last: t.last,
                days: subtract_day_stats(&t.days, p.map(|x| &x.days)),
            })
        })
        .collect();

    let artists: Vec<NameEntry> = current
        .artists
        .iter()
        .filter_map(|a| {
            let lower = a.name.to_lowercase();
            let p = prev.and_then(|pb| pb.artists.iter().find(|x| x.name.to_lowercase() == lower));
            let ms = (a.ms - p.map(|x| x.ms).unwrap_or(0)).max(0);
            let plays = (a.plays - p.map(|x| x.plays).unwrap_or(0)).max(0);
            if ms == 0 && plays == 0 {
                return None;
            }
            Some(NameEntry {
                name: a.name.clone(),
                id: a.id.clone(),
                sub: a.sub.clone(),
                art: a.art.clone(),
                ms,
                plays,
                days: subtract_day_stats(&a.days, p.map(|x| &x.days)),
            })
        })
        .collect();

    let albums: Vec<NameEntry> = current
        .albums
        .iter()
        .filter_map(|a| {
            let key = album_key(a.id.as_deref(), &a.name, a.sub.as_deref().unwrap_or(""));
            let p = prev.and_then(|pb| {
                pb.albums
                    .iter()
                    .find(|x| album_key(x.id.as_deref(), &x.name, x.sub.as_deref().unwrap_or("")) == key)
            });
            let ms = (a.ms - p.map(|x| x.ms).unwrap_or(0)).max(0);
            let plays = (a.plays - p.map(|x| x.plays).unwrap_or(0)).max(0);
            if ms == 0 && plays == 0 {
                return None;
            }
            Some(NameEntry {
                name: a.name.clone(),
                id: a.id.clone(),
                sub: a.sub.clone(),
                art: a.art.clone(),
                ms,
                plays,
                days: subtract_day_stats(&a.days, p.map(|x| &x.days)),
            })
        })
        .collect();

    let mut hours = vec![0i64; 24];
    for i in 0..24 {
        let cur_h = current.hours.get(i).copied().unwrap_or(0);
        let prev_h = prev.and_then(|pb| pb.hours.get(i).copied()).unwrap_or(0);
        hours[i] = (cur_h - prev_h).max(0);
    }

    let mut days = HashMap::new();
    for (&day, &ms) in &current.days {
        let prev_ms = prev.and_then(|pb| pb.days.get(&day).copied()).unwrap_or(0);
        let diff = (ms - prev_ms).max(0);
        if diff > 0 {
            days.insert(day, diff);
        }
    }

    let track_days = current
        .track_days
        .as_ref()
        .map(|td| subtract_day_stats(td, prev.and_then(|pb| pb.track_days.as_ref())));
    let artist_days = current
        .artist_days
        .as_ref()
        .map(|ad| subtract_day_stats(ad, prev.and_then(|pb| pb.artist_days.as_ref())));
    let album_days = current
        .album_days
        .as_ref()
        .map(|ad| subtract_day_stats(ad, prev.and_then(|pb| pb.album_days.as_ref())));

    let has_any = !tracks.is_empty()
        || !artists.is_empty()
        || !albums.is_empty()
        || !days.is_empty()
        || hours.iter().any(|&h| h > 0);
    if !has_any {
        return None;
    }

    Some(StoredBucket {
        version: current.version,
        month: current.month.clone(),
        tracks,
        artists,
        albums,
        hours,
        days,
        track_days,
        artist_days,
        album_days,
    })
}

fn absorb_optional_days(dst: &mut Option<HashMap<String, DayStats>>, src: Option<&HashMap<String, DayStats>>) {
    let Some(s_map) = src else {
        return;
    };
    let d_map = dst.get_or_insert_with(HashMap::new);
    for (k, v) in s_map {
        let d = d_map.entry(k.clone()).or_default();
        d.ms += v.ms;
        d.plays += v.plays;
    }
}

fn merge_bucket_into_list(buckets: &mut Vec<StoredBucket>, delta: &StoredBucket) {
    if let Some(dst) = buckets.iter_mut().find(|b| b.month == delta.month) {
        for t in &delta.tracks {
            if let Some(existing) = dst.tracks.iter_mut().find(|x| x.id == t.id) {
                absorb_track(existing, t);
            } else {
                dst.tracks.push(t.clone());
            }
        }
        for a in &delta.artists {
            let lower = a.name.to_lowercase();
            if let Some(existing) = dst.artists.iter_mut().find(|x| x.name.to_lowercase() == lower) {
                absorb_name(existing, a);
            } else {
                dst.artists.push(a.clone());
            }
        }
        for alb in &delta.albums {
            let key = album_key(alb.id.as_deref(), &alb.name, alb.sub.as_deref().unwrap_or(""));
            if let Some(existing) = dst
                .albums
                .iter_mut()
                .find(|x| album_key(x.id.as_deref(), &x.name, x.sub.as_deref().unwrap_or("")) == key)
            {
                absorb_name(existing, alb);
            } else {
                dst.albums.push(alb.clone());
            }
        }
        if dst.hours.len() < 24 {
            dst.hours.resize(24, 0);
        }
        for (i, h) in delta.hours.iter().enumerate().take(24) {
            dst.hours[i] += *h;
        }
        for (day, ms) in &delta.days {
            *dst.days.entry(*day).or_insert(0) += *ms;
        }
        absorb_optional_days(&mut dst.track_days, delta.track_days.as_ref());
        absorb_optional_days(&mut dst.artist_days, delta.artist_days.as_ref());
        absorb_optional_days(&mut dst.album_days, delta.album_days.as_ref());
    } else {
        buckets.push(delta.clone());
        buckets.sort_by(|a, b| a.month.cmp(&b.month));
    }
}

fn merge_pc_delta_into_backup(
    phone_file: &mut BackupFile,
    own_buckets: &[StoredBucket],
    snapshot_dir: &std::path::Path,
    full_history: bool,
) -> Result<(usize, i64), String> {
    let mut merged_months = 0usize;
    let mut added_ms = 0i64;
    fs::create_dir_all(snapshot_dir).map_err(|e| format!("Failed creating phone snapshot dir: {e}"))?;

    for cur in own_buckets {
        let snap_path = snapshot_dir.join(format!("{}.json", cur.month));
        let prev = if full_history {
            None
        } else {
            fs::read(&snap_path)
                .ok()
                .and_then(|bytes| serde_json::from_slice::<StoredBucket>(&bytes).ok())
        };
        if let Some(delta) = subtract_bucket(cur, prev.as_ref()) {
            added_ms += delta.tracks.iter().map(|t| t.ms).sum::<i64>();
            merge_bucket_into_list(&mut phone_file.listening, &delta);
            merged_months += 1;
        }
        if let Ok(bytes) = serde_json::to_vec(cur) {
            let _ = atomic_write(&snap_path, &bytes);
        }
    }
    phone_file.exported_at = chrono::Utc::now().to_rfc3339();
    Ok((merged_months, added_ms))
}

fn synced_hash(month: &str) -> Option<String> {
    let bytes = fs::read(listening_synced_dir().join(format!("{month}.json"))).ok()?;
    Some(hex::encode(Sha256::digest(&bytes)))
}

fn write_synced(month: &str, bytes: &[u8]) {
    let _ = atomic_write(&listening_synced_dir().join(format!("{month}.json")), bytes);
}

fn gzip(raw: &[u8]) -> Result<Vec<u8>, String> {
    let mut enc = GzEncoder::new(Vec::new(), Compression::default());
    enc.write_all(raw).map_err(|e| e.to_string())?;
    enc.finish().map_err(|e| e.to_string())
}

fn gunzip(gz: &[u8]) -> Result<Vec<u8>, String> {
    let mut dec = GzDecoder::new(gz);
    let mut out = Vec::new();
    dec.read_to_end(&mut out).map_err(|e| e.to_string())?;
    Ok(out)
}

fn period_covers(
    period: &str,
    month: &str,
    today: NaiveDate,
    week_start: Option<NaiveDate>,
    week_end: Option<NaiveDate>,
) -> bool {
    let Ok(start_of_month) = NaiveDate::parse_from_str(&format!("{month}-01"), "%Y-%m-%d") else {
        return period == "ALL_TIME";
    };
    match period {
        "THIS_MONTH" => start_of_month.year() == today.year() && start_of_month.month() == today.month(),
        "THIS_YEAR" => start_of_month.year() == today.year(),
        "THIS_WEEK" => {
            if let (Some(ws), Some(we)) = (week_start, week_end) {
                let next_month = if start_of_month.month() == 12 {
                    NaiveDate::from_ymd_opt(start_of_month.year() + 1, 1, 1).unwrap()
                } else {
                    NaiveDate::from_ymd_opt(start_of_month.year(), start_of_month.month() + 1, 1).unwrap()
                };
                let end_of_month = next_month - ChronoDuration::days(1);
                !(we < start_of_month || ws > end_of_month)
            } else {
                true
            }
        }
        _ => true,
    }
}

fn sum_week_range(days: &HashMap<String, DayStats>, ws: NaiveDate, we: NaiveDate) -> (i64, i32) {
    let mut ms = 0i64;
    let mut plays = 0i32;
    for (k, v) in days {
        if let Ok(d) = NaiveDate::parse_from_str(k, "%Y-%m-%d") {
            if d >= ws && d <= we {
                ms += v.ms;
                plays += v.plays;
            }
        }
    }
    (ms, plays)
}

fn absorb_track(dst: &mut TrackEntry, src: &TrackEntry) {
    dst.ms += src.ms;
    dst.plays += src.plays;
    dst.last = dst.last.max(src.last);
    if dst.album.is_none() {
        dst.album = src.album.clone();
    }
    if dst.album_id.is_none() {
        dst.album_id = src.album_id.clone();
    }
    if dst.artist_id.is_none() {
        dst.artist_id = src.artist_id.clone();
    }
    if dst.art.is_none() {
        dst.art = src.art.clone();
    }
    for (k, v) in &src.days {
        let d = dst.days.entry(k.clone()).or_default();
        d.ms += v.ms;
        d.plays += v.plays;
    }
}

fn absorb_name(dst: &mut NameEntry, src: &NameEntry) {
    dst.ms += src.ms;
    dst.plays += src.plays;
    if dst.id.is_none() {
        dst.id = src.id.clone();
    }
    if dst.art.is_none() {
        dst.art = src.art.clone();
    }
    for (k, v) in &src.days {
        let d = dst.days.entry(k.clone()).or_default();
        d.ms += v.ms;
        d.plays += v.plays;
    }
}

fn primary_artist(credit: &str) -> Option<String> {
    let trimmed = credit.trim();
    if trimmed.is_empty() {
        return None;
    }
    for sep in [" feat.", " ft.", " & ", ", ", " x ", " × "] {
        if let Some(idx) = trimmed.to_lowercase().find(sep) {
            let lead = trimmed[..idx].trim();
            if !lead.is_empty() {
                return Some(lead.to_string());
            }
        }
    }
    Some(trimmed.to_string())
}

fn album_key(id: Option<&str>, name: &str, artist: &str) -> String {
    if let Some(i) = id {
        if !i.is_empty() {
            return i.to_string();
        }
    }
    format!("{}\x1f{}", name.to_lowercase(), artist.to_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_primary_artist_across_separators() {
        assert_eq!(primary_artist("Daft Punk feat. Pharrell").as_deref(), Some("Daft Punk"));
        assert_eq!(primary_artist("Fred again.. & Baby Keem").as_deref(), Some("Fred again.."));
        assert_eq!(primary_artist("  Solo Artist  ").as_deref(), Some("Solo Artist"));
        assert_eq!(primary_artist("   "), None);
    }

    #[test]
    fn period_filter_matches_android_month_buckets() {
        let today = NaiveDate::from_ymd_opt(2026, 4, 15).unwrap();
        assert!(period_covers("THIS_MONTH", "2026-04", today, None, None));
        assert!(!period_covers("THIS_MONTH", "2026-03", today, None, None));
        assert!(period_covers("THIS_YEAR", "2026-01", today, None, None));
        assert!(!period_covers("THIS_YEAR", "2025-12", today, None, None));
        assert!(period_covers("ALL_TIME", "2022-05", today, None, None));
    }

    #[test]
    fn backup_file_v1_roundtrips_android_schema() {
        let raw = r#"{
            "app": "bitchord",
            "version": 1,
            "versionName": "2.4.0",
            "exportedAt": "2026-04-01T12:00:00Z",
            "settings": {},
            "listening": [
                {
                    "v": 1,
                    "month": "2026-04",
                    "tracks": [
                        {
                            "id": "abc123",
                            "title": "Lossless Song",
                            "artist": "HiRes Artist",
                            "album": "Master Album",
                            "ms": 185000,
                            "plays": 2,
                            "last": 1775000000000,
                            "days": { "2026-04-01": { "ms": 185000, "plays": 2 } }
                        }
                    ],
                    "artists": [],
                    "albums": [],
                    "hours": [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 185000, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
                    "days": { "1": 185000 }
                }
            ]
        }"#;
        let parsed: BackupFile = serde_json::from_str(raw).unwrap();
        assert_eq!(parsed.app, "bitchord");
        assert_eq!(parsed.listening.len(), 1);
        assert_eq!(parsed.listening[0].tracks[0].ms, 185000);
        let serialized = serde_json::to_string(&parsed).unwrap();
        let reparsed: BackupFile = serde_json::from_str(&serialized).unwrap();
        assert_eq!(reparsed.listening[0].month, "2026-04");
    }

    #[test]
    fn google_oauth_url_preserves_required_query_params() {
        let u = build_google_oauth_url(
            "123-abc.apps.googleusercontent.com",
            "http://127.0.0.1:54321/callback",
            "appdata",
            "challenge_xyz",
            Some("user@gmail.com"),
        );
        let pairs: HashMap<String, String> = u.query_pairs().into_owned().collect();
        assert_eq!(pairs.get("client_id").map(String::as_str), Some("123-abc.apps.googleusercontent.com"));
        assert_eq!(pairs.get("redirect_uri").map(String::as_str), Some("http://127.0.0.1:54321/callback"));
        assert_eq!(pairs.get("response_type").map(String::as_str), Some("code"));
        assert_eq!(pairs.get("code_challenge").map(String::as_str), Some("challenge_xyz"));
        assert_eq!(pairs.get("code_challenge_method").map(String::as_str), Some("S256"));
        assert_eq!(pairs.get("login_hint").map(String::as_str), Some("user@gmail.com"));
        assert!(pairs.get("scope").unwrap().contains("drive.appdata"));
    }

    #[test]
    fn open_external_rejects_non_http_schemes() {
        assert!(open_external_url_in_browser("file:///C:/Windows/calc.exe").is_err());
        assert!(open_external_url_in_browser("cmd:calc").is_err());
    }

    #[test]
    fn phone_merge_adds_pc_delta_without_double_counting() {
        let temp = std::env::temp_dir().join(format!("bitchord_phone_merge_{}", uuid::Uuid::new_v4()));
        let mut phone_file = BackupFile {
            app: "bitchord".to_string(),
            version: 1,
            version_name: "2.4.0".to_string(),
            exported_at: "2026-12-05T10:00:00Z".to_string(),
            settings: HashMap::from([(
                "keepMe".to_string(),
                BackupPrefValue {
                    kind: "bool".to_string(),
                    value: Some("true".to_string()),
                    values: Vec::new(),
                },
            )]),
            listening: vec![StoredBucket {
                version: 1,
                month: "2026-12".to_string(),
                tracks: vec![TrackEntry {
                    id: "songA".to_string(),
                    title: "Phone Song".to_string(),
                    artist: "Artist A".to_string(),
                    ms: 600_000,
                    plays: 3,
                    last: 100,
                    days: HashMap::from([("2026-12-05".to_string(), DayStats { ms: 600_000, plays: 3 })]),
                    ..Default::default()
                }],
                artists: Vec::new(),
                albums: Vec::new(),
                hours: {
                    let mut h = vec![0; 24];
                    h[10] = 600_000;
                    h
                },
                days: HashMap::from([(5, 600_000)]),
                track_days: None,
                artist_days: None,
                album_days: None,
            }],
        };

        // Day 1 on PC: songB = 5m
        let pc_day1 = vec![StoredBucket {
            version: 1,
            month: "2026-12".to_string(),
            tracks: vec![TrackEntry {
                id: "songB".to_string(),
                title: "PC Song".to_string(),
                artist: "Artist B".to_string(),
                ms: 300_000,
                plays: 2,
                last: 200,
                days: HashMap::from([("2026-12-05".to_string(), DayStats { ms: 300_000, plays: 2 })]),
                ..Default::default()
            }],
            artists: Vec::new(),
            albums: Vec::new(),
            hours: {
                let mut h = vec![0; 24];
                h[12] = 300_000;
                h
            },
            days: HashMap::from([(5, 300_000)]),
            track_days: None,
            artist_days: None,
            album_days: None,
        }];

        let (m1, ms1) = merge_pc_delta_into_backup(&mut phone_file, &pc_day1, &temp, false).unwrap();
        assert_eq!(m1, 1);
        assert_eq!(ms1, 300_000);
        assert!(phone_file.settings.contains_key("keepMe"));
        assert_eq!(phone_file.listening[0].tracks.len(), 2);
        assert_eq!(
            phone_file.listening[0].tracks.iter().find(|t| t.id == "songB").unwrap().ms,
            300_000
        );

        // Day 2: phone exported its new backup containing songA (10m) + songB (5m previously merged)
        // PC played songB for 2m more (total 7m on PC). Delta added to phone must ONLY be +2m!
        let mut pc_day2 = pc_day1.clone();
        pc_day2[0].tracks[0].ms = 420_000;
        pc_day2[0].tracks[0].plays = 3;
        pc_day2[0]
            .tracks[0]
            .days
            .insert("2026-12-06".to_string(), DayStats { ms: 120_000, plays: 1 });
        pc_day2[0].hours[14] = 120_000;
        pc_day2[0].days.insert(6, 120_000);

        let (m2, ms2) = merge_pc_delta_into_backup(&mut phone_file, &pc_day2, &temp, false).unwrap();
        assert_eq!(m2, 1);
        assert_eq!(ms2, 120_000);
        let song_b = phone_file.listening[0].tracks.iter().find(|t| t.id == "songB").unwrap();
        assert_eq!(song_b.ms, 420_000);
        assert_eq!(song_b.plays, 3);
        assert_eq!(phone_file.listening[0].days.get(&6).copied(), Some(120_000));

        let _ = fs::remove_dir_all(&temp);
    }

    #[test]
    fn drive_config_defaults_to_desktop_only_replay() {
        let cfg = DriveSyncConfig::default();
        assert!(!cfg.include_peer_stats);
        assert_eq!(cfg.last_phone_sync_at, 0);
    }
}
