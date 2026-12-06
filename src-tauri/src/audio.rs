use parking_lot::Mutex;
use rubato::{FftFixedInOut, Resampler};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, VecDeque};
use std::f64::consts::PI;
use std::fs::{self, File};
use std::io::{Cursor, Write};
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
#[cfg(target_os = "macos")]
use std::sync::atomic::AtomicU32;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{CodecType, DecoderOptions, CODEC_TYPE_AAC, CODEC_TYPE_ALAC, CODEC_TYPE_FLAC, CODEC_TYPE_MP3, CODEC_TYPE_OPUS, CODEC_TYPE_PCM_S16LE, CODEC_TYPE_PCM_S24LE, CODEC_TYPE_PCM_S32LE, CODEC_TYPE_VORBIS};
use symphonia::core::errors::Error as SymphoniaError;
use symphonia::core::formats::{FormatOptions, SeekMode, SeekTo};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;
use symphonia::core::units::{Time, TimeBase};
use tauri::{AppHandle, Emitter};
use tokio::sync::oneshot;
#[cfg(windows)]
use wasapi::{Device, DeviceCollection, Direction, SampleType, ShareMode, StreamMode, WaveFormat};
#[cfg(target_os = "macos")]
use coreaudio::audio_unit::audio_format::LinearPcmFlags;
#[cfg(target_os = "macos")]
use coreaudio::audio_unit::macos_helpers::{
    audio_unit_from_device_id, get_audio_device_ids_for_scope, get_audio_device_supports_scope,
    get_available_sample_rates, get_default_device_id, get_device_name, get_hogging_pid,
    set_device_sample_rate, toggle_hog_mode, AliveListener,
};
#[cfg(target_os = "macos")]
use coreaudio::audio_unit::render_callback::{self, data};
#[cfg(target_os = "macos")]
use coreaudio::audio_unit::{AudioUnit, Element, SampleFormat, Scope, StreamFormat};
#[cfg(target_os = "linux")]
use alsa::device_name::HintIter;
#[cfg(target_os = "linux")]
use alsa::pcm::{Access, Format, HwParams, State, PCM};
#[cfg(target_os = "linux")]
use alsa::{Direction as AlsaDirection, ValueOr};

use crate::storage::{audio_cache_dir, load_desktop_settings};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioDeviceInfo {
    pub id: String,
    pub name: String,
    pub is_default: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AudioTelemetry {
    pub codec: Option<String>,
    pub sample_rate_hz: Option<u32>,
    pub bit_depth: Option<u32>,
    pub bitrate_kbps: Option<u32>,
    pub channels: Option<u32>,
    pub output_sample_rate_hz: Option<u32>,
    pub output_bit_depth: Option<u32>,
    pub output_device: Option<String>,
    pub wasapi_mode: String,
    pub bit_exact: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioPlaybackState {
    pub active: bool,
    pub status: String,
    pub position_sec: f64,
    pub duration_sec: f64,
    pub volume: f32,
    pub muted: bool,
    pub telemetry: AudioTelemetry,
    pub error: Option<String>,
    #[serde(default)]
    pub alignment_offset_ms: Option<i64>,
}

enum EngineCmd {
    Load {
        generation: u64,
        file_path: PathBuf,
        start_sec: f64,
        autoplay: bool,
        hint_ext: Option<String>,
        hint_kbps: Option<u32>,
        bit_perfect: bool,
        device_id: Option<String>,
        alignment_offset_ms: Option<i64>,
    },
    SetPaused {
        paused: bool,
        ack: Option<oneshot::Sender<AudioPlaybackState>>,
    },
    Seek {
        seconds: f64,
        ack: Option<oneshot::Sender<AudioPlaybackState>>,
    },
    SetVolume(f32),
    SetMuted(bool),
    Stop,
}

pub struct AudioEngine {
    http: reqwest::Client,
    cmd_tx: Sender<EngineCmd>,
    generation: Arc<AtomicU64>,
    state: Arc<Mutex<AudioPlaybackState>>,
    stop_flag: Arc<AtomicBool>,
    align_cache: Arc<Mutex<HashMap<(String, String), Option<i64>>>>,
}

impl AudioEngine {
    pub fn new(app: AppHandle) -> Self {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(60))
            .build()
            .expect("audio reqwest client");
        let (cmd_tx, cmd_rx) = mpsc::channel();
        let state = Arc::new(Mutex::new(AudioPlaybackState {
            active: false,
            status: "idle".to_string(),
            position_sec: 0.0,
            duration_sec: 0.0,
            volume: 1.0,
            muted: false,
            telemetry: AudioTelemetry::default(),
            error: None,
            alignment_offset_ms: None,
        }));
        let generation = Arc::new(AtomicU64::new(0));
        let stop_flag = Arc::new(AtomicBool::new(false));
        let align_cache = Arc::new(Mutex::new(HashMap::new()));

        let st_clone = Arc::clone(&state);
        let gen_clone = Arc::clone(&generation);
        std::thread::Builder::new()
            .name("bitchord-native-audio".to_string())
            .spawn(move || audio_worker(app, cmd_rx, st_clone, gen_clone))
            .expect("spawn audio worker");

        Self {
            http,
            cmd_tx,
            generation,
            state,
            stop_flag,
            align_cache,
        }
    }

    pub fn list_devices(&self) -> Vec<AudioDeviceInfo> {
        list_native_devices()
    }

    pub fn get_state(&self) -> AudioPlaybackState {
        self.state.lock().clone()
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn load_url(
        &self,
        url: &str,
        transport: Option<&str>,
        codec_hint: Option<&str>,
        kbps_hint: Option<u32>,
        start_sec: f64,
        autoplay: bool,
        reference_url: Option<&str>,
        video_id: Option<&str>,
    ) -> Result<AudioPlaybackState, String> {
        let gen = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        self.stop_flag.store(true, Ordering::SeqCst);

        {
            let mut st = self.state.lock();
            st.active = true;
            st.status = "loading".to_string();
            st.position_sec = start_sec;
            st.error = None;
            st.alignment_offset_ms = None;
        }

        let cache_key = hex::encode(Sha256::digest(url.as_bytes()));
        let ref_pair = video_id
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .map(|v| (v.to_string(), cache_key.clone()));

        let cached_align = ref_pair
            .as_ref()
            .and_then(|k| self.align_cache.lock().get(k).copied());

        let (media_res, ref_bytes) = if cached_align.is_none() {
            if let Some(ref_url) = reference_url.filter(|u| !u.trim().is_empty()) {
                let (m, r) = tokio::join!(
                    self.prepare_media_file(url, transport, codec_hint, gen),
                    self.fetch_reference_prefix(ref_url)
                );
                (m, r)
            } else {
                (self.prepare_media_file(url, transport, codec_hint, gen).await, None)
            }
        } else {
            (self.prepare_media_file(url, transport, codec_hint, gen).await, None)
        };

        let (file_path, ext) = media_res?;
        if self.generation.load(Ordering::SeqCst) != gen {
            return Err("Superseded by newer track".to_string());
        }

        let alignment_offset_ms = if let Some(cached) = cached_align {
            cached
        } else if let Some(ref_data) = ref_bytes {
            let addon_path = file_path.clone();
            let addon_ext = ext.clone();
            let measured = tokio::task::spawn_blocking(move || {
                measure_alignment_offset_ms(&ref_data, &addon_path, addon_ext.as_deref())
            })
            .await
            .ok()
            .flatten();
            if let Some(k) = ref_pair {
                let mut cache = self.align_cache.lock();
                if cache.len() > 256 {
                    cache.clear();
                }
                cache.insert(k, measured);
            }
            measured
        } else {
            None
        };

        if self.generation.load(Ordering::SeqCst) != gen {
            return Err("Superseded by newer track".to_string());
        }

        let settings = load_desktop_settings();
        let _ = self.cmd_tx.send(EngineCmd::Load {
            generation: gen,
            file_path,
            start_sec,
            autoplay,
            hint_ext: ext,
            hint_kbps: kbps_hint,
            bit_perfect: settings.bit_perfect,
            device_id: settings.output_device_id,
            alignment_offset_ms,
        });

        // Wait briefly for decoder probe & WASAPI open to populate initial telemetry
        let deadline = Instant::now() + Duration::from_secs(6);
        while Instant::now() < deadline {
            if self.generation.load(Ordering::SeqCst) != gen {
                return Err("Superseded by newer track".to_string());
            }
            let snap = self.state.lock().clone();
            if snap.status == "playing" || snap.status == "paused" {
                return Ok(snap);
            }
            if snap.status == "error" {
                return Err(snap.error.unwrap_or_else(|| "Audio playback error".to_string()));
            }
            tokio::time::sleep(Duration::from_millis(15)).await;
        }
        Ok(self.state.lock().clone())
    }

    pub async fn measure_alignment(
        &self,
        url: &str,
        transport: Option<&str>,
        codec_hint: Option<&str>,
        reference_url: &str,
        video_id: Option<&str>,
    ) -> Option<i64> {
        let cache_key = hex::encode(Sha256::digest(url.as_bytes()));
        let ref_pair = video_id
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .map(|v| (v.to_string(), cache_key.clone()));

        if let Some(k) = &ref_pair {
            if let Some(cached) = self.align_cache.lock().get(k).copied() {
                return cached;
            }
        }

        let gen = self.generation.load(Ordering::SeqCst);
        let (media_res, ref_bytes) = tokio::join!(
            self.prepare_media_file(url, transport, codec_hint, gen),
            self.fetch_reference_prefix(reference_url)
        );
        let (addon_path, addon_ext) = media_res.ok()?;
        let ref_data = ref_bytes?;
        let measured = tokio::task::spawn_blocking(move || {
            measure_alignment_offset_ms(&ref_data, &addon_path, addon_ext.as_deref())
        })
        .await
        .ok()
        .flatten();
        if let Some(k) = ref_pair {
            let mut cache = self.align_cache.lock();
            if cache.len() > 256 {
                cache.clear();
            }
            cache.insert(k, measured);
        }
        measured
    }

    async fn fetch_reference_prefix(&self, url: &str) -> Option<Vec<u8>> {
        let user_agent = if cfg!(target_os = "macos") {
            "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36"
        } else if cfg!(target_os = "linux") {
            "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36"
        } else {
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36"
        };
        let resp = self
            .http
            .get(url)
            .header("Range", "bytes=0-870399")
            .header("User-Agent", user_agent)
            .timeout(Duration::from_millis(3500))
            .send()
            .await
            .ok()?;
        if !(resp.status().is_success() || resp.status().as_u16() == 206) {
            return None;
        }
        let bytes = resp.bytes().await.ok()?;
        if bytes.len() < 4096 {
            return None;
        }
        Some(bytes.to_vec())
    }

    pub async fn set_paused(&self, paused: bool) -> AudioPlaybackState {
        let (tx, rx) = oneshot::channel();
        if self
            .cmd_tx
            .send(EngineCmd::SetPaused {
                paused,
                ack: Some(tx),
            })
            .is_err()
        {
            return self.get_state();
        }
        match tokio::time::timeout(Duration::from_secs(2), rx).await {
            Ok(Ok(st)) => st,
            _ => self.get_state(),
        }
    }

    pub async fn seek(&self, seconds: f64) -> AudioPlaybackState {
        let (tx, rx) = oneshot::channel();
        if self
            .cmd_tx
            .send(EngineCmd::Seek {
                seconds: seconds.max(0.0),
                ack: Some(tx),
            })
            .is_err()
        {
            return self.get_state();
        }
        match tokio::time::timeout(Duration::from_secs(3), rx).await {
            Ok(Ok(st)) => st,
            _ => self.get_state(),
        }
    }

    pub fn set_volume(&self, volume: f32) {
        let clamped = volume.clamp(0.0, 1.0);
        self.state.lock().volume = clamped;
        let _ = self.cmd_tx.send(EngineCmd::SetVolume(clamped));
    }

    pub fn set_muted(&self, muted: bool) {
        self.state.lock().muted = muted;
        let _ = self.cmd_tx.send(EngineCmd::SetMuted(muted));
    }

    pub fn stop(&self) {
        self.generation.fetch_add(1, Ordering::SeqCst);
        let _ = self.cmd_tx.send(EngineCmd::Stop);
        let mut st = self.state.lock();
        st.active = false;
        st.status = "idle".to_string();
        st.position_sec = 0.0;
        st.duration_sec = 0.0;
        st.alignment_offset_ms = None;
    }

    async fn prepare_media_file(
        &self,
        url: &str,
        transport: Option<&str>,
        codec_hint: Option<&str>,
        gen: u64,
    ) -> Result<(PathBuf, Option<String>), String> {
        let cache = audio_cache_dir();
        let _ = fs::create_dir_all(&cache);
        prune_cache_if_needed(&cache);

        let key = hex::encode(Sha256::digest(url.as_bytes()));
        let is_manifest = matches!(transport, Some("dash") | Some("hls"))
            || url.contains(".mpd")
            || url.contains(".m3u8");

        if is_manifest {
            // Check if DASH MPD resolves to a single direct BaseURL first (fast, no external tools required)
            if transport == Some("dash") || url.contains(".mpd") {
                if let Ok(resp) = self
                    .http
                    .get(url)
                    .header("User-Agent", format!("BitChord/v{}", env!("CARGO_PKG_VERSION")))
                    .send()
                    .await
                {
                    if let Ok(xml) = resp.text().await {
                        if let Some(direct_media) = extract_single_dash_base_url(&xml, url) {
                            return self.download_progressive(&direct_media, &key, codec_hint, gen).await;
                        }
                    }
                }
            }

            let out_flac = cache.join(format!("{key}.flac"));
            if out_flac.exists() {
                return Ok((out_flac, Some("flac".to_string())));
            }
            if let Some(ffmpeg) = find_ffmpeg() {
                let url_owned = url.to_string();
                let out_tmp = cache.join(format!("{key}.tmp.flac"));
                let out_final = out_flac.clone();
                let status = tokio::task::spawn_blocking(move || {
                    Command::new(ffmpeg)
                        .args([
                            "-hide_banner",
                            "-loglevel",
                            "error",
                            "-y",
                            "-i",
                            &url_owned,
                            "-vn",
                            "-c:a",
                            "flac",
                            out_tmp.to_str().unwrap_or_default(),
                        ])
                        .status()
                        .map(|s| (s.success(), out_tmp))
                })
                .await
                .map_err(|e| format!("FFmpeg task failed: {e}"))?;

                match status {
                    Ok((true, tmp)) => {
                        if out_final.exists() {
                            let _ = fs::remove_file(&out_final);
                        }
                        fs::rename(&tmp, &out_final).map_err(|e| format!("Cache rename failed: {e}"))?;
                        return Ok((out_final, Some("flac".to_string())));
                    }
                    Ok((false, tmp)) => {
                        let _ = fs::remove_file(tmp);
                        return Err("FFmpeg could not decode DASH/HLS lossless stream".to_string());
                    }
                    Err(e) => return Err(format!("Failed spawning ffmpeg: {e}")),
                }
            }
            return Err("Segmented DASH/HLS addon stream requires ffmpeg on PATH".to_string());
        }

        self.download_progressive(url, &key, codec_hint, gen).await
    }

    async fn download_progressive(
        &self,
        url: &str,
        key: &str,
        codec_hint: Option<&str>,
        gen: u64,
    ) -> Result<(PathBuf, Option<String>), String> {
        let ext = guess_ext(url, codec_hint);
        let cache = audio_cache_dir();
        let target = cache.join(format!("{key}.{}", ext.as_deref().unwrap_or("audio")));
        if target.exists() && fs::metadata(&target).map(|m| m.len() > 4096).unwrap_or(false) {
            return Ok((target, ext));
        }

        let mut resp = self
            .http
            .get(url)
            .header("User-Agent", format!("BitChord/v{}", env!("CARGO_PKG_VERSION")))
            .send()
            .await
            .map_err(|e| format!("Addon media download failed: {e}"))?;

        if !resp.status().is_success() {
            return Err(format!("Addon media CDN returned HTTP {}", resp.status().as_u16()));
        }

        let tmp = cache.join(format!("{key}.part"));
        let mut file = File::create(&tmp).map_err(|e| format!("Cache write error: {e}"))?;
        while let Some(chunk) = resp
            .chunk()
            .await
            .map_err(|e| format!("Stream read error: {e}"))?
        {
            if self.generation.load(Ordering::SeqCst) != gen {
                drop(file);
                let _ = fs::remove_file(&tmp);
                return Err("Superseded".to_string());
            }
            file.write_all(&chunk).map_err(|e| format!("Disk write failed: {e}"))?;
        }
        file.flush().map_err(|e| format!("Disk flush failed: {e}"))?;
        drop(file);
        if target.exists() {
            let _ = fs::remove_file(&target);
        }
        fs::rename(&tmp, &target).map_err(|e| format!("Cache rename failed: {e}"))?;
        Ok((target, ext))
    }
}

fn guess_ext(url: &str, codec_hint: Option<&str>) -> Option<String> {
    if let Some(h) = codec_hint {
        let l = h.to_ascii_lowercase();
        if matches!(l.as_str(), "flac" | "alac" | "wav" | "mp3" | "aac" | "m4a" | "mp4" | "ogg" | "opus") {
            return Some(if l == "alac" || l == "aac" { "m4a".to_string() } else { l });
        }
    }
    let clean = url.split('?').next().unwrap_or(url);
    let ext = clean.rsplit('.').next()?.to_ascii_lowercase();
    if matches!(ext.as_str(), "flac" | "m4a" | "mp4" | "wav" | "mp3" | "ogg" | "opus" | "aac" | "webm") {
        Some(ext)
    } else {
        None
    }
}

fn find_ffmpeg() -> Option<PathBuf> {
    let bin_name = if cfg!(windows) { "ffmpeg.exe" } else { "ffmpeg" };
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let bundled = dir.join(bin_name);
            if bundled.exists() {
                return Some(bundled);
            }
        }
    }
    if let Ok(path) = std::env::var("PATH") {
        for dir in std::env::split_paths(&path) {
            let cand = dir.join(bin_name);
            if cand.exists() {
                return Some(cand);
            }
        }
    }
    #[cfg(windows)]
    {
        let fallback = PathBuf::from(r"C:\yt-dlp\ffmpeg.exe");
        if fallback.exists() {
            return Some(fallback);
        }
    }
    #[cfg(target_os = "macos")]
    {
        for candidate in [
            "/opt/homebrew/bin/ffmpeg",
            "/usr/local/bin/ffmpeg",
            "/opt/local/bin/ffmpeg",
        ] {
            let path = PathBuf::from(candidate);
            if path.exists() {
                return Some(path);
            }
        }
    }
    #[cfg(target_os = "linux")]
    {
        for fallback in ["/usr/bin/ffmpeg", "/usr/local/bin/ffmpeg"] {
            let p = PathBuf::from(fallback);
            if p.exists() {
                return Some(p);
            }
        }
    }
    None
}

fn extract_single_dash_base_url(xml: &str, manifest_url: &str) -> Option<String> {
    // Only take <BaseURL> if there is no SegmentTemplate/SegmentList chunking
    if xml.contains("<SegmentTemplate") || xml.contains("<SegmentList") {
        return None;
    }
    let start = xml.find("<BaseURL>")?;
    let rest = &xml[start + 9..];
    let end = rest.find("</BaseURL>")?;
    let raw = rest[..end].trim();
    if raw.is_empty() {
        return None;
    }
    if raw.starts_with("http://") || raw.starts_with("https://") {
        return Some(raw.to_string());
    }
    url::Url::parse(manifest_url).ok()?.join(raw).ok().map(|u| u.to_string())
}

fn prune_cache_if_needed(cache: &PathBuf) {
    if let Ok(entries) = fs::read_dir(cache) {
        let mut files: Vec<(PathBuf, std::time::SystemTime, u64)> = entries
            .flatten()
            .filter_map(|e| {
                let meta = e.metadata().ok()?;
                if !meta.is_file() {
                    return None;
                }
                let mtime = meta.modified().unwrap_or(std::time::UNIX_EPOCH);
                Some((e.path(), mtime, meta.len()))
            })
            .collect();
        let total: u64 = files.iter().map(|f| f.2).sum();
        if total > 512 * 1024 * 1024 {
            files.sort_by_key(|f| f.1);
            let mut freed = 0u64;
            for (path, _, len) in files {
                if total - freed <= 256 * 1024 * 1024 {
                    break;
                }
                if fs::remove_file(path).is_ok() {
                    freed += len;
                }
            }
        }
    }
}

#[cfg(windows)]
pub fn list_native_devices() -> Vec<AudioDeviceInfo> {
    let _ = wasapi::initialize_mta();
    let default_id = wasapi::get_default_device(&Direction::Render)
        .ok()
        .and_then(|d| d.get_id().ok());
    let mut list = Vec::new();
    if let Ok(col) = DeviceCollection::new(&Direction::Render) {
        if let Ok(count) = col.get_nbr_devices() {
            for i in 0..count {
                if let Ok(dev) = col.get_device_at_index(i) {
                    if let (Ok(id), Ok(name)) = (dev.get_id(), dev.get_friendlyname()) {
                        let is_default = default_id.as_deref() == Some(id.as_str());
                        list.push(AudioDeviceInfo {
                            id,
                            name,
                            is_default,
                        });
                    }
                }
            }
        }
    }
    list
}

#[cfg(target_os = "macos")]
pub fn list_native_devices() -> Vec<AudioDeviceInfo> {
    let default_id = get_default_device_id(false);
    let mut list = Vec::new();
    if let Ok(ids) = get_audio_device_ids_for_scope(Scope::Output) {
        for id in ids {
            if !get_audio_device_supports_scope(id, Scope::Output).unwrap_or(false) {
                continue;
            }
            let name = get_device_name(id).unwrap_or_else(|_| format!("Audio Device {id}"));
            let is_default = default_id == Some(id);
            list.push(AudioDeviceInfo {
                id: format!("{id}:{name}"),
                name,
                is_default,
            });
        }
    }
    list
}

#[cfg(target_os = "linux")]
pub fn list_native_devices() -> Vec<AudioDeviceInfo> {
    let mut list = Vec::new();
    let mut seen = std::collections::HashSet::new();

    if let Ok(hints) = HintIter::new_str(None, "pcm") {
        for hint in hints {
            if matches!(hint.direction, Some(AlsaDirection::Capture)) {
                continue;
            }
            let Some(name) = hint.name else {
                continue;
            };
            let trimmed = name.trim();
            if trimmed.is_empty() {
                continue;
            }
            // Keep default, pipewire, pulse, and physical / front / iec958 / hdmi hardware outputs
            let keep = trimmed == "default"
                || trimmed == "pipewire"
                || trimmed == "pulse"
                || trimmed.starts_with("hw:")
                || trimmed.starts_with("plughw:")
                || trimmed.starts_with("front:")
                || trimmed.starts_with("iec958:")
                || trimmed.starts_with("hdmi:");
            if !keep || !seen.insert(trimmed.to_string()) {
                continue;
            }
            let desc = hint
                .desc
                .as_deref()
                .map(|d| d.lines().map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join(" — "))
                .filter(|d| !d.is_empty())
                .unwrap_or_else(|| trimmed.to_string());
            let label = if trimmed == "default" {
                "System Default (PipeWire / PulseAudio / ALSA)".to_string()
            } else {
                format!("{desc} [{trimmed}]")
            };
            list.push(AudioDeviceInfo {
                id: trimmed.to_string(),
                name: label,
                is_default: trimmed == "default",
            });
        }
    }

    if !list.iter().any(|d| d.id == "default") {
        list.insert(
            0,
            AudioDeviceInfo {
                id: "default".to_string(),
                name: "System Default (PipeWire / PulseAudio / ALSA)".to_string(),
                is_default: true,
            },
        );
    }

    list
}

#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
pub fn list_native_devices() -> Vec<AudioDeviceInfo> {
    Vec::new()
}

#[cfg(windows)]
fn resolve_device(device_id: Option<&str>) -> Result<Device, String> {
    let _ = wasapi::initialize_mta();
    if let Some(wanted) = device_id {
        if !wanted.is_empty() && wanted != "default" {
            if let Ok(col) = DeviceCollection::new(&Direction::Render) {
                if let Ok(count) = col.get_nbr_devices() {
                    for i in 0..count {
                        if let Ok(dev) = col.get_device_at_index(i) {
                            if dev.get_id().ok().as_deref() == Some(wanted) {
                                return Ok(dev);
                            }
                        }
                    }
                }
            }
        }
    }
    wasapi::get_default_device(&Direction::Render).map_err(|e| format!("No default Windows audio device: {e}"))
}

#[cfg(target_os = "macos")]
fn resolve_coreaudio_device(device_id: Option<&str>) -> Result<u32, String> {
    if let Some(wanted) = device_id {
        if !wanted.is_empty() && wanted != "default" {
            if let Ok(ids) = get_audio_device_ids_for_scope(Scope::Output) {
                let wanted_name = wanted.split_once(':').map(|(_, n)| n).unwrap_or(wanted);
                for &id in &ids {
                    if !get_audio_device_supports_scope(id, Scope::Output).unwrap_or(false) {
                        continue;
                    }
                    let name = get_device_name(id).unwrap_or_default();
                    let composite = format!("{id}:{name}");
                    if composite == wanted || id.to_string() == wanted {
                        return Ok(id);
                    }
                }
                for &id in &ids {
                    if !get_audio_device_supports_scope(id, Scope::Output).unwrap_or(false) {
                        continue;
                    }
                    if get_device_name(id).ok().as_deref() == Some(wanted_name) {
                        return Ok(id);
                    }
                }
            }
        }
    }
    get_default_device_id(false).ok_or_else(|| "No default macOS audio output device".to_string())
}

#[cfg(target_os = "linux")]
#[derive(Clone, Copy)]
enum AlsaSampleFormat {
    F32,
    I32,
    I24In32,
    I16,
}

#[cfg(windows)]
struct BackendOutput {
    audio_client: wasapi::AudioClient,
    render_client: wasapi::AudioRenderClient,
    event_handle: wasapi::Handle,
}

#[cfg(target_os = "macos")]
struct BackendOutput {
    device_id: u32,
    out_channels: usize,
    hog_claimed: bool,
    audio_unit: Mutex<AudioUnit>,
    alive_listener: Box<AliveListener>,
    shared_q: Arc<Mutex<VecDeque<f32>>>,
    cb_paused: Arc<AtomicBool>,
    cb_muted: Arc<AtomicBool>,
    cb_volume_bits: Arc<AtomicU32>,
    target_buf_samples: usize,
}

#[cfg(target_os = "macos")]
impl Drop for BackendOutput {
    fn drop(&mut self) {
        let _ = self.audio_unit.lock().stop();
        if self.hog_claimed {
            let my_pid = std::process::id() as i32;
            if get_hogging_pid(self.device_id).ok() == Some(my_pid) {
                let _ = toggle_hog_mode(self.device_id);
            }
        }
    }
}

#[cfg(target_os = "linux")]
struct BackendOutput {
    pcm: PCM,
    sample_format: AlsaSampleFormat,
    can_pause: bool,
    buffer_frames: usize,
}

struct ActiveSession {
    #[allow(dead_code)]
    generation: u64,
    format: Box<dyn symphonia::core::formats::FormatReader>,
    decoder: Box<dyn symphonia::core::codecs::Decoder>,
    track_id: u32,
    src_rate: u32,
    src_channels: usize,
    time_base: Option<TimeBase>,
    duration_sec: f64,
    backend: BackendOutput,
    out_rate: u32,
    out_channels: usize,
    out_bits: u32,
    out_float: bool,
    exclusive: bool,
    resampler: Option<FftFixedInOut<f32>>,
    resample_in: Vec<Vec<f32>>,
    pcm_queue: VecDeque<f32>,
    paused: bool,
    frames_written: u64,
    seek_base_sec: f64,
    volume: f32,
    muted: bool,
}

fn codec_label(codec: CodecType) -> &'static str {
    match codec {
        CODEC_TYPE_FLAC => "FLAC",
        CODEC_TYPE_ALAC => "ALAC",
        CODEC_TYPE_MP3 => "MP3",
        CODEC_TYPE_AAC => "AAC",
        CODEC_TYPE_OPUS => "Opus",
        CODEC_TYPE_VORBIS => "Vorbis",
        CODEC_TYPE_PCM_S16LE | CODEC_TYPE_PCM_S24LE | CODEC_TYPE_PCM_S32LE => "PCM",
        _ => "Audio",
    }
}

fn audio_worker(
    app: AppHandle,
    rx: Receiver<EngineCmd>,
    shared: Arc<Mutex<AudioPlaybackState>>,
    latest_gen: Arc<AtomicU64>,
) {
    #[cfg(windows)]
    let _ = wasapi::initialize_mta();
    let mut session: Option<ActiveSession> = None;
    let mut last_emit = Instant::now();

    loop {
        // Drain pending commands; wake immediately when paused or on macOS pump interval.
        let mut commands = Vec::new();
        if session.is_none() {
            match rx.recv() {
                Ok(c) => commands.push(c),
                Err(_) => break,
            }
        } else if cfg!(target_os = "macos") || session.as_ref().is_some_and(|s| s.paused) {
            if let Ok(c) = rx.recv_timeout(Duration::from_millis(12)) {
                commands.push(c);
            }
        }
        while let Ok(c) = rx.try_recv() {
            commands.push(c);
        }

        for cmd in commands {
            match cmd {
                EngineCmd::Load {
                    generation,
                    file_path,
                    start_sec,
                    autoplay,
                    hint_ext,
                    hint_kbps,
                    bit_perfect,
                    device_id,
                    alignment_offset_ms,
                } => {
                    if latest_gen.load(Ordering::SeqCst) != generation {
                        continue;
                    }
                    if let Some(old) = session.take() {
                        backend_stop(&old.backend);
                    }
                    match open_session(
                        generation,
                        &file_path,
                        start_sec,
                        autoplay,
                        hint_ext.as_deref(),
                        hint_kbps,
                        bit_perfect,
                        device_id.as_deref(),
                        &shared,
                    ) {
                        Ok((new_sess, telemetry)) => {
                            let snap = {
                                let mut st = shared.lock();
                                st.active = true;
                                st.status = if autoplay { "playing" } else { "paused" }.to_string();
                                st.position_sec = new_sess.seek_base_sec;
                                st.duration_sec = new_sess.duration_sec;
                                st.telemetry = telemetry;
                                st.error = None;
                                st.alignment_offset_ms = alignment_offset_ms;
                                st.clone()
                            };
                            let _ = app.emit("audio:state", snap);
                            session = Some(new_sess);
                        }
                        Err(err) => {
                            let snap = {
                                let mut st = shared.lock();
                                st.active = false;
                                st.status = "error".to_string();
                                st.error = Some(err);
                                st.alignment_offset_ms = None;
                                st.clone()
                            };
                            let _ = app.emit("audio:state", snap);
                        }
                    }
                }
                EngineCmd::SetPaused { paused, ack } => {
                    if let Some(ref mut s) = session {
                        s.paused = paused;
                        if paused {
                            backend_pause(s);
                        } else {
                            let _ = backend_resume(s);
                            last_emit = Instant::now();
                        }
                        let snap = {
                            let mut st = shared.lock();
                            st.status = if paused { "paused" } else { "playing" }.to_string();
                            st.position_sec = session_live_position_sec(s);
                            st.clone()
                        };
                        let _ = app.emit("audio:state", snap.clone());
                        if let Some(tx) = ack {
                            let _ = tx.send(snap);
                        }
                    } else if let Some(tx) = ack {
                        let _ = tx.send(shared.lock().clone());
                    }
                }
                EngineCmd::Seek { seconds, ack } => {
                    if let Some(ref mut s) = session {
                        backend_reset(&s.backend);
                        let landed = seek_session_accurate(s, seconds);
                        let snap = {
                            let mut st = shared.lock();
                            st.position_sec = landed;
                            st.clone()
                        };
                        if !s.paused {
                            let _ = backend_start(&s.backend);
                            last_emit = Instant::now();
                        }
                        let _ = app.emit("audio:state", snap.clone());
                        if let Some(tx) = ack {
                            let _ = tx.send(snap);
                        }
                    } else if let Some(tx) = ack {
                        let _ = tx.send(shared.lock().clone());
                    }
                }
                EngineCmd::SetVolume(vol) => {
                    if let Some(ref mut s) = session {
                        s.volume = vol;
                        sync_output_volume_mute(s);
                    }
                }
                EngineCmd::SetMuted(muted) => {
                    if let Some(ref mut s) = session {
                        s.muted = muted;
                        sync_output_volume_mute(s);
                    }
                }
                EngineCmd::Stop => {
                    if let Some(old) = session.take() {
                        backend_stop(&old.backend);
                    }
                    let _ = app.emit("audio:state", shared.lock().clone());
                }
            }
        }

        if let Some(ref mut s) = session {
            if s.paused {
                continue;
            }
            if !backend_wait(&s.backend, 100) {
                continue;
            }
            match pump_audio_frames(s) {
                Ok(true) => {
                    let pos = session_live_position_sec(s);
                    shared.lock().position_sec = pos.min(s.duration_sec.max(pos));
                    if last_emit.elapsed() >= Duration::from_millis(80) {
                        last_emit = Instant::now();
                        let _ = app.emit("audio:state", shared.lock().clone());
                    }
                }
                Ok(false) => {
                    // End of stream
                    backend_drain(&s.backend);
                    let dur = s.duration_sec;
                    session = None;
                    {
                        let mut st = shared.lock();
                        st.status = "ended".to_string();
                        st.position_sec = dur;
                    }
                    let _ = app.emit("audio:state", shared.lock().clone());
                }
                Err(err) => {
                    backend_stop(&s.backend);
                    session = None;
                    {
                        let mut st = shared.lock();
                        st.status = "error".to_string();
                        st.error = Some(err);
                    }
                    let _ = app.emit("audio:state", shared.lock().clone());
                }
            }
        }
    }
}

#[cfg(target_os = "macos")]
fn sync_output_volume_mute(s: &mut ActiveSession) {
    s.backend
        .cb_volume_bits
        .store(s.volume.to_bits(), Ordering::Relaxed);
    s.backend.cb_muted.store(s.muted, Ordering::Relaxed);
}

#[cfg(not(target_os = "macos"))]
fn sync_output_volume_mute(_s: &mut ActiveSession) {}

struct OpenedBackend {
    backend: BackendOutput,
    device_name: String,
    out_rate: u32,
    out_channels: usize,
    out_bits: u32,
    out_float: bool,
    used_exclusive: bool,
    mode_label: String,
}

#[cfg(windows)]
fn open_backend(
    device_id: Option<&str>,
    sample_rate: u32,
    channels: usize,
    bit_depth: u32,
    bit_perfect: bool,
) -> Result<OpenedBackend, String> {
    let device = resolve_device(device_id)?;
    let device_name = device.get_friendlyname().unwrap_or_else(|_| "Windows Output".to_string());
    let mut audio_client = device
        .get_iaudioclient()
        .map_err(|e| format!("WASAPI client init failed: {e}"))?;

    let mix_fmt = audio_client
        .get_mixformat()
        .map_err(|e| format!("WASAPI mix format error: {e}"))?;

    let mut used_exclusive = false;
    let mut out_fmt = mix_fmt.clone();
    let mut mode_label = "WASAPI Shared".to_string();

    if bit_perfect {
        let try_bits = if bit_depth >= 24 { 24 } else { 16 };
        let store_bits = if try_bits == 24 { 32 } else { 16 };
        let desired = WaveFormat::new(
            store_bits,
            try_bits,
            &SampleType::Int,
            sample_rate as usize,
            channels,
            None,
        );
        if audio_client.is_supported(&desired, &ShareMode::Exclusive).is_ok() {
            let (def_period, _) = audio_client
                .get_device_period()
                .unwrap_or((100_000, 100_000));
            if audio_client
                .initialize_client(
                    &desired,
                    &Direction::Render,
                    &StreamMode::EventsExclusive { period_hns: def_period },
                )
                .is_ok()
            {
                used_exclusive = true;
                out_fmt = desired;
                mode_label = "WASAPI Exclusive (Bit-Perfect)".to_string();
            }
        }
        if !used_exclusive {
            audio_client = device
                .get_iaudioclient()
                .map_err(|e| format!("WASAPI client re-init failed: {e}"))?;
            mode_label = "WASAPI Shared (Exclusive refused by device)".to_string();
        }
    }

    if !used_exclusive {
        let shared_desired = WaveFormat::new(
            32,
            32,
            &SampleType::Float,
            mix_fmt.get_samplespersec() as usize,
            mix_fmt.get_nchannels() as usize,
            None,
        );
        let (_, min_period) = audio_client.get_device_period().unwrap_or((100_000, 100_000));
        audio_client
            .initialize_client(
                &shared_desired,
                &Direction::Render,
                &StreamMode::EventsShared {
                    autoconvert: true,
                    buffer_duration_hns: min_period * 2,
                },
            )
            .map_err(|e| format!("WASAPI shared mode failed: {e}"))?;
        out_fmt = shared_desired;
    }

    let event_handle = audio_client
        .set_get_eventhandle()
        .map_err(|e| format!("WASAPI event handle error: {e}"))?;
    let render_client = audio_client
        .get_audiorenderclient()
        .map_err(|e| format!("WASAPI render client error: {e}"))?;

    let out_rate = out_fmt.get_samplespersec();
    let out_channels = out_fmt.get_nchannels() as usize;
    let out_bits = out_fmt.get_bitspersample() as u32;
    let out_float = out_fmt.get_subformat().map(|s| s == SampleType::Float).unwrap_or(!used_exclusive);

    Ok(OpenedBackend {
        backend: BackendOutput {
            audio_client,
            render_client,
            event_handle,
        },
        device_name,
        out_rate,
        out_channels,
        out_bits,
        out_float,
        used_exclusive,
        mode_label,
    })
}

#[cfg(target_os = "linux")]
fn alsa_friendly_name(pcm_id: &str) -> String {
    list_native_devices()
        .into_iter()
        .find(|d| d.id == pcm_id)
        .map(|d| d.name)
        .unwrap_or_else(|| {
            if pcm_id == "default" {
                "System Default (PipeWire / PulseAudio / ALSA)".to_string()
            } else {
                pcm_id.to_string()
            }
        })
}

#[cfg(target_os = "linux")]
fn resolve_direct_hw_candidate(device_id: Option<&str>) -> Option<String> {
    if let Some(id) = device_id.map(str::trim).filter(|s| !s.is_empty() && *s != "default" && *s != "__default__") {
        if id.starts_with("hw:") {
            return Some(id.to_string());
        }
        if let Some(rest) = id.strip_prefix("plughw:") {
            return Some(format!("hw:{rest}"));
        }
        if let Some(rest) = id.strip_prefix("front:") {
            return Some(format!("hw:{rest}"));
        }
    }
    list_native_devices()
        .into_iter()
        .find(|d| d.id.starts_with("hw:"))
        .map(|d| d.id)
}

#[cfg(target_os = "linux")]
fn try_open_alsa_pcm(
    pcm_name: &str,
    sample_rate: u32,
    channels: usize,
    formats: &[Format],
) -> Result<(BackendOutput, u32, usize, u32, bool), String> {
    let pcm = PCM::new(pcm_name, AlsaDirection::Playback, false)
        .map_err(|e| format!("ALSA open '{pcm_name}' failed: {e}"))?;

    let mut chosen_fmt = None;
    for &fmt in formats {
        let hwp = HwParams::any(&pcm).map_err(|e| format!("ALSA HwParams failed: {e}"))?;
        if hwp.set_access(Access::RWInterleaved).is_err() {
            continue;
        }
        if hwp.set_format(fmt).is_err() {
            continue;
        }
        let _ = hwp.set_channels_near(channels.max(1) as u32);
        let _ = hwp.set_rate_near(sample_rate, ValueOr::Nearest);
        let _ = hwp.set_buffer_time_near(80_000, ValueOr::Nearest);
        let _ = hwp.set_period_time_near(20_000, ValueOr::Nearest);
        if pcm.hw_params(&hwp).is_ok() {
            chosen_fmt = Some(fmt);
            break;
        }
    }

    let fmt = chosen_fmt.ok_or_else(|| format!("ALSA device '{pcm_name}' refused supported PCM formats"))?;
    let (out_rate, out_channels, can_pause, buffer_frames) = {
        let hwp = pcm.hw_params_current().map_err(|e| format!("ALSA current hw_params failed: {e}"))?;
        let out_rate = hwp.get_rate().unwrap_or(sample_rate);
        let out_channels = hwp.get_channels().unwrap_or(channels.max(1) as u32) as usize;
        let can_pause = hwp.can_pause();
        let buffer_frames = (hwp.get_buffer_size().unwrap_or(2048).max(256)) as usize;
        (out_rate, out_channels, can_pause, buffer_frames)
    };

    let (sample_format, out_bits, out_float) = match fmt {
        Format::FloatLE => (AlsaSampleFormat::F32, 32, true),
        Format::S32LE => (AlsaSampleFormat::I32, 32, false),
        Format::S24LE => (AlsaSampleFormat::I24In32, 24, false),
        _ => (AlsaSampleFormat::I16, 16, false),
    };

    pcm.prepare().map_err(|e| format!("ALSA prepare failed: {e}"))?;

    Ok((
        BackendOutput {
            pcm,
            sample_format,
            can_pause,
            buffer_frames,
        },
        out_rate,
        out_channels,
        out_bits,
        out_float,
    ))
}

#[cfg(target_os = "linux")]
fn open_backend(
    device_id: Option<&str>,
    sample_rate: u32,
    channels: usize,
    bit_depth: u32,
    bit_perfect: bool,
) -> Result<OpenedBackend, String> {
    let selected = device_id
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != "__default__")
        .unwrap_or("default");

    let mut exclusive_refused = false;
    if bit_perfect {
        if let Some(hw_id) = resolve_direct_hw_candidate(Some(selected)) {
            let formats = if bit_depth >= 24 {
                [Format::S32LE, Format::S24LE, Format::FloatLE, Format::S16LE]
            } else {
                [Format::S16LE, Format::S32LE, Format::FloatLE, Format::S24LE]
            };
            if let Ok((backend, out_rate, out_channels, out_bits, out_float)) =
                try_open_alsa_pcm(&hw_id, sample_rate, channels, &formats)
            {
                let mode_label = if out_rate == sample_rate {
                    "ALSA Direct (Bit-Perfect)".to_string()
                } else {
                    "ALSA Direct (Hardware Rate)".to_string()
                };
                return Ok(OpenedBackend {
                    backend,
                    device_name: alsa_friendly_name(&hw_id),
                    out_rate,
                    out_channels,
                    out_bits,
                    out_float,
                    used_exclusive: true,
                    mode_label,
                });
            }
        }
        exclusive_refused = true;
    }

    let shared_formats = [Format::FloatLE, Format::S32LE, Format::S16LE];
    let (backend, out_rate, out_channels, out_bits, out_float, used_id) =
        match try_open_alsa_pcm(selected, sample_rate, channels, &shared_formats) {
            Ok(res) => (res.0, res.1, res.2, res.3, res.4, selected.to_string()),
            Err(err) if selected != "default" => {
                let res = try_open_alsa_pcm("default", sample_rate, channels, &shared_formats)
                    .map_err(|fallback_err| format!("{err}; fallback default failed: {fallback_err}"))?;
                (res.0, res.1, res.2, res.3, res.4, "default".to_string())
            }
            Err(err) => return Err(err),
        };

    let mode_label = if exclusive_refused {
        "ALSA / PipeWire Shared (Hardware busy)".to_string()
    } else {
        "ALSA / PipeWire Shared".to_string()
    };

    Ok(OpenedBackend {
        backend,
        device_name: alsa_friendly_name(&used_id),
        out_rate,
        out_channels,
        out_bits,
        out_float,
        used_exclusive: false,
        mode_label,
    })
}

#[cfg(windows)]
fn backend_start(b: &BackendOutput) -> Result<(), String> {
    b.audio_client
        .start_stream()
        .map_err(|e| format!("WASAPI start stream failed: {e}"))
}

#[cfg(target_os = "linux")]
fn backend_start(b: &BackendOutput) -> Result<(), String> {
    match b.pcm.state() {
        State::Running => Ok(()),
        State::Paused => b.pcm.pause(false).map_err(|e| format!("ALSA resume failed: {e}")),
        _ => b.pcm.prepare().map_err(|e| format!("ALSA prepare failed: {e}")),
    }
}

#[cfg(windows)]
fn backend_stop(b: &BackendOutput) {
    let _ = b.audio_client.stop_stream();
}

#[cfg(windows)]
fn backend_drain(b: &BackendOutput) {
    let _ = b.audio_client.stop_stream();
}

#[cfg(target_os = "linux")]
fn backend_stop(b: &BackendOutput) {
    let _ = b.pcm.drop();
}

#[cfg(target_os = "linux")]
fn backend_drain(b: &BackendOutput) {
    let _ = b.pcm.drain();
}

#[cfg(windows)]
fn backend_reset(b: &BackendOutput) {
    let _ = b.audio_client.stop_stream();
    let _ = b.audio_client.reset_stream();
}

#[cfg(target_os = "linux")]
fn backend_reset(b: &BackendOutput) {
    let _ = b.pcm.drop();
    let _ = b.pcm.prepare();
}

#[cfg(windows)]
fn backend_pause(s: &mut ActiveSession) {
    let _ = s.backend.audio_client.stop_stream();
}

#[cfg(target_os = "linux")]
fn backend_pause(s: &mut ActiveSession) {
    if s.backend.can_pause && s.backend.pcm.state() == State::Running {
        if s.backend.pcm.pause(true).is_ok() {
            return;
        }
    }
    let pos = session_live_position_sec(s);
    let _ = s.backend.pcm.drop();
    s.seek_base_sec = pos;
    s.frames_written = 0;
}

#[cfg(windows)]
fn backend_resume(s: &mut ActiveSession) -> Result<(), String> {
    backend_start(&s.backend)
}

#[cfg(target_os = "linux")]
fn backend_resume(s: &mut ActiveSession) -> Result<(), String> {
    if s.backend.can_pause && s.backend.pcm.state() == State::Paused {
        s.backend
            .pcm
            .pause(false)
            .map_err(|e| format!("ALSA unpause failed: {e}"))
    } else {
        let _ = s.backend.pcm.prepare();
        let target = s.seek_base_sec;
        seek_session_accurate(s, target);
        Ok(())
    }
}

#[cfg(windows)]
fn backend_wait(b: &BackendOutput, timeout_ms: u32) -> bool {
    b.event_handle.wait_for_event(timeout_ms).is_ok()
}

#[cfg(target_os = "linux")]
fn backend_wait(b: &BackendOutput, timeout_ms: u32) -> bool {
    match b.pcm.wait(Some(timeout_ms)) {
        Ok(ready) => ready,
        Err(e) => {
            let _ = b.pcm.recover(e.errno(), true);
            true
        }
    }
}

#[cfg(windows)]
fn backend_current_padding(b: &BackendOutput, exclusive: bool) -> u64 {
    if exclusive {
        0
    } else {
        b.audio_client.get_current_padding().unwrap_or(0) as u64
    }
}

#[cfg(target_os = "linux")]
fn backend_current_padding(b: &BackendOutput, _exclusive: bool) -> u64 {
    b.pcm.delay().unwrap_or(0).max(0) as u64
}

#[cfg(windows)]
fn backend_available_frames(b: &BackendOutput, exclusive: bool) -> Result<usize, String> {
    let buffer_frames = b
        .audio_client
        .get_buffer_size()
        .map_err(|e| format!("WASAPI buffer count failed: {e}"))? as u64;
    let padding = backend_current_padding(b, exclusive);
    Ok(buffer_frames.saturating_sub(padding) as usize)
}

#[cfg(target_os = "linux")]
fn backend_available_frames(b: &BackendOutput, _exclusive: bool) -> Result<usize, String> {
    match b.pcm.avail_update() {
        Ok(frames) => Ok((frames.max(0) as usize).min(b.buffer_frames)),
        Err(e) => {
            b.pcm
                .recover(e.errno(), true)
                .map_err(|rec| format!("ALSA stream recovery failed: {rec}"))?;
            let frames = b
                .pcm
                .avail_update()
                .map_err(|e2| format!("ALSA avail_update failed: {e2}"))?;
            Ok((frames.max(0) as usize).min(b.buffer_frames))
        }
    }
}

#[cfg(windows)]
fn backend_write_samples(s: &mut ActiveSession, write_frames: usize) -> Result<(), String> {
    let gain = if s.muted { 0.0 } else { s.volume };
    let block_align = (s.out_bits as usize / 8) * s.out_channels;
    let mut byte_buf = Vec::with_capacity(write_frames * block_align);

    for _ in 0..(write_frames * s.out_channels) {
        let sample = (s.pcm_queue.pop_front().unwrap_or(0.0) * gain).clamp(-1.0, 1.0);
        if s.out_float {
            byte_buf.extend_from_slice(&sample.to_le_bytes());
        } else if s.out_bits == 32 {
            // 24-bit padded in 32-bit container or 32-bit int
            let v = (sample * 2_147_483_647.0) as i32;
            byte_buf.extend_from_slice(&v.to_le_bytes());
        } else {
            let v = (sample * 32_767.0) as i16;
            byte_buf.extend_from_slice(&v.to_le_bytes());
        }
    }

    s.backend
        .render_client
        .write_to_device(write_frames, &byte_buf, None)
        .map_err(|e| format!("WASAPI write failed: {e}"))?;
    s.frames_written += write_frames as u64;
    Ok(())
}

#[cfg(target_os = "linux")]
fn backend_write_samples(s: &mut ActiveSession, write_frames: usize) -> Result<(), String> {
    let gain = if s.muted { 0.0 } else { s.volume };
    let total_samples = write_frames * s.out_channels;
    let mut raw = Vec::with_capacity(total_samples);
    for _ in 0..total_samples {
        raw.push((s.pcm_queue.pop_front().unwrap_or(0.0) * gain).clamp(-1.0, 1.0));
    }

    let mut written_frames = 0usize;
    match s.backend.sample_format {
        AlsaSampleFormat::F32 => {
            let io = s.backend.pcm.io_f32().map_err(|e| format!("ALSA f32 IO failed: {e}"))?;
            while written_frames < write_frames {
                let slice = &raw[written_frames * s.out_channels..];
                match io.writei(slice) {
                    Ok(0) => break,
                    Ok(n) => written_frames += n,
                    Err(e) => {
                        s.backend
                            .pcm
                            .recover(e.errno(), true)
                            .map_err(|rec| format!("ALSA write recovery failed: {rec}"))?;
                    }
                }
            }
        }
        AlsaSampleFormat::I32 => {
            let buf: Vec<i32> = raw.iter().map(|&v| (v * 2_147_483_647.0) as i32).collect();
            let io = s.backend.pcm.io_i32().map_err(|e| format!("ALSA i32 IO failed: {e}"))?;
            while written_frames < write_frames {
                let slice = &buf[written_frames * s.out_channels..];
                match io.writei(slice) {
                    Ok(0) => break,
                    Ok(n) => written_frames += n,
                    Err(e) => {
                        s.backend
                            .pcm
                            .recover(e.errno(), true)
                            .map_err(|rec| format!("ALSA write recovery failed: {rec}"))?;
                    }
                }
            }
        }
        AlsaSampleFormat::I24In32 => {
            let buf: Vec<i32> = raw.iter().map(|&v| (v * 8_388_607.0) as i32).collect();
            let io = s.backend.pcm.io_i32().map_err(|e| format!("ALSA i24 IO failed: {e}"))?;
            while written_frames < write_frames {
                let slice = &buf[written_frames * s.out_channels..];
                match io.writei(slice) {
                    Ok(0) => break,
                    Ok(n) => written_frames += n,
                    Err(e) => {
                        s.backend
                            .pcm
                            .recover(e.errno(), true)
                            .map_err(|rec| format!("ALSA write recovery failed: {rec}"))?;
                    }
                }
            }
        }
        AlsaSampleFormat::I16 => {
            let buf: Vec<i16> = raw.iter().map(|&v| (v * 32_767.0) as i16).collect();
            let io = s.backend.pcm.io_i16().map_err(|e| format!("ALSA i16 IO failed: {e}"))?;
            while written_frames < write_frames {
                let slice = &buf[written_frames * s.out_channels..];
                match io.writei(slice) {
                    Ok(0) => break,
                    Ok(n) => written_frames += n,
                    Err(e) => {
                        s.backend
                            .pcm
                            .recover(e.errno(), true)
                            .map_err(|rec| format!("ALSA write recovery failed: {rec}"))?;
                    }
                }
            }
        }
    }

    s.frames_written += written_frames as u64;
    Ok(())
}

#[cfg(target_os = "macos")]
fn open_backend(
    device_id: Option<&str>,
    sample_rate: u32,
    _channels: usize,
    _bit_depth: u32,
    bit_perfect: bool,
) -> Result<OpenedBackend, String> {
    let dev_id = resolve_coreaudio_device(device_id)?;
    let device_name = get_device_name(dev_id).unwrap_or_else(|_| "macOS Output".to_string());
    let mut hog_claimed = false;
    let mut mode_label = "CoreAudio Shared".to_string();

    if bit_perfect {
        let my_pid = std::process::id() as i32;
        let cur_hog = get_hogging_pid(dev_id).unwrap_or(-1);
        if cur_hog == my_pid {
            hog_claimed = true;
        } else if cur_hog == -1 {
            if let Ok(new_pid) = toggle_hog_mode(dev_id) {
                if new_pid == my_pid {
                    hog_claimed = true;
                }
            }
        }

        if let Ok(ranges) = get_available_sample_rates(dev_id) {
            let target = sample_rate as f64;
            if ranges
                .iter()
                .any(|r| target >= r.mMinimum - 1.0 && target <= r.mMaximum + 1.0)
            {
                let _ = set_device_sample_rate(dev_id, target);
            }
        }

        if hog_claimed {
            mode_label = "CoreAudio Exclusive (Bit-Perfect)".to_string();
        } else {
            mode_label = "CoreAudio Shared (Exclusive refused by device)".to_string();
        }
    }

    let mut audio_unit = audio_unit_from_device_id(dev_id, false)
        .map_err(|e| format!("CoreAudio device init failed: {e:?}"))?;
    let hw_fmt = audio_unit
        .output_stream_format()
        .map_err(|e| format!("CoreAudio stream format query failed: {e:?}"))?;
    let out_rate = (hw_fmt.sample_rate.round() as u32).max(1);
    let out_channels = (hw_fmt.channels as usize).clamp(1, 8);
    let out_bits = 32u32;

    let stream_fmt = StreamFormat {
        sample_rate: out_rate as f64,
        sample_format: SampleFormat::F32,
        flags: LinearPcmFlags::IS_FLOAT | LinearPcmFlags::IS_PACKED,
        channels: out_channels as u32,
    };
    let _ = audio_unit.uninitialize();
    audio_unit
        .set_stream_format(stream_fmt, Scope::Input, Element::Output)
        .map_err(|e| format!("CoreAudio set stream format failed: {e:?}"))?;

    let target_buf_samples = (out_rate as usize / 2).max(4096) * out_channels.max(1);
    let shared_q = Arc::new(Mutex::new(VecDeque::with_capacity(
        out_rate as usize * out_channels * 2,
    )));
    let cb_paused = Arc::new(AtomicBool::new(true));
    let cb_muted = Arc::new(AtomicBool::new(false));
    let cb_volume_bits = Arc::new(AtomicU32::new(1.0_f32.to_bits()));

    let q_ref = Arc::clone(&shared_q);
    let p_ref = Arc::clone(&cb_paused);
    let m_ref = Arc::clone(&cb_muted);
    let v_ref = Arc::clone(&cb_volume_bits);

    type Args = render_callback::Args<data::Interleaved<f32>>;
    audio_unit
        .set_render_callback(move |args: Args| {
            let buf = args.data.buffer;
            if p_ref.load(Ordering::Relaxed) {
                buf.fill(0.0);
                return Ok(());
            }
            let gain = if m_ref.load(Ordering::Relaxed) {
                0.0
            } else {
                f32::from_bits(v_ref.load(Ordering::Relaxed))
            };
            let consumed = {
                let mut q = q_ref.lock();
                let take = buf.len().min(q.len());
                for dst in buf.iter_mut().take(take) {
                    let s = q.pop_front().unwrap_or(0.0);
                    *dst = if gain >= 0.9999 {
                        s
                    } else {
                        (s * gain).clamp(-1.0, 1.0)
                    };
                }
                take
            };
            if consumed < buf.len() {
                buf[consumed..].fill(0.0);
            }
            Ok(())
        })
        .map_err(|e| format!("CoreAudio render callback error: {e:?}"))?;

    audio_unit
        .initialize()
        .map_err(|e| format!("CoreAudio AudioUnit initialize failed: {e:?}"))?;

    let mut alive_listener = Box::new(AliveListener::new(dev_id));
    let _ = alive_listener.register();

    Ok(OpenedBackend {
        backend: BackendOutput {
            device_id: dev_id,
            out_channels,
            hog_claimed,
            audio_unit: Mutex::new(audio_unit),
            alive_listener,
            shared_q,
            cb_paused,
            cb_muted,
            cb_volume_bits,
            target_buf_samples,
        },
        device_name,
        out_rate,
        out_channels,
        out_bits,
        out_float: true,
        used_exclusive: hog_claimed,
        mode_label,
    })
}

#[cfg(target_os = "macos")]
fn backend_start(b: &BackendOutput) -> Result<(), String> {
    b.cb_paused.store(false, Ordering::SeqCst);
    b.audio_unit
        .lock()
        .start()
        .map_err(|e| format!("CoreAudio start stream failed: {e:?}"))
}

#[cfg(target_os = "macos")]
fn backend_stop(b: &BackendOutput) {
    b.cb_paused.store(true, Ordering::SeqCst);
    let _ = b.audio_unit.lock().stop();
}

#[cfg(target_os = "macos")]
fn backend_drain(b: &BackendOutput) {
    let started = Instant::now();
    while started.elapsed() < Duration::from_millis(1000) {
        if !b.alive_listener.is_alive()
            || b.cb_paused.load(Ordering::Relaxed)
            || b.shared_q.lock().is_empty()
        {
            break;
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    backend_stop(b);
}

#[cfg(target_os = "macos")]
fn backend_reset(b: &BackendOutput) {
    backend_stop(b);
    b.shared_q.lock().clear();
}

#[cfg(target_os = "macos")]
fn backend_pause(s: &mut ActiveSession) {
    backend_stop(&s.backend);
}

#[cfg(target_os = "macos")]
fn backend_resume(s: &mut ActiveSession) -> Result<(), String> {
    backend_start(&s.backend)
}

#[cfg(target_os = "macos")]
fn backend_wait(b: &BackendOutput, timeout_ms: u32) -> bool {
    if !b.alive_listener.is_alive() || b.shared_q.lock().len() < b.target_buf_samples / 2 {
        return true;
    }
    std::thread::sleep(Duration::from_millis(timeout_ms.min(20) as u64));
    true
}

#[cfg(target_os = "macos")]
fn backend_current_padding(b: &BackendOutput, _exclusive: bool) -> u64 {
    (b.shared_q.lock().len() / b.out_channels.max(1)) as u64
}

#[cfg(target_os = "macos")]
fn backend_available_frames(b: &BackendOutput, _exclusive: bool) -> Result<usize, String> {
    if !b.alive_listener.is_alive() {
        return Err("Audio output device was disconnected".to_string());
    }
    let current_queued = b.shared_q.lock().len();
    let deficit_samples = b.target_buf_samples.saturating_sub(current_queued);
    Ok(deficit_samples / b.out_channels.max(1))
}

#[cfg(target_os = "macos")]
fn backend_write_samples(s: &mut ActiveSession, write_frames: usize) -> Result<(), String> {
    let total_samples = write_frames * s.out_channels;
    let mut q = s.backend.shared_q.lock();
    for _ in 0..total_samples {
        q.push_back(s.pcm_queue.pop_front().unwrap_or(0.0));
    }
    s.frames_written += write_frames as u64;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn open_session(
    generation: u64,
    path: &PathBuf,
    start_sec: f64,
    autoplay: bool,
    hint_ext: Option<&str>,
    hint_kbps: Option<u32>,
    bit_perfect: bool,
    device_id: Option<&str>,
    shared: &Arc<Mutex<AudioPlaybackState>>,
) -> Result<(ActiveSession, AudioTelemetry), String> {
    let file = File::open(path).map_err(|e| format!("Failed opening cached audio: {e}"))?;
    let file_len = file.metadata().map(|m| m.len()).unwrap_or(0);
    let mss = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = hint_ext {
        hint.with_extension(ext);
    }

    let probed = symphonia::default::get_probe()
        .format(&hint, mss, &FormatOptions::default(), &MetadataOptions::default())
        .map_err(|e| format!("Unsupported or corrupt audio container: {e}"))?;

    let format = probed.format;
    let track = format
        .default_track()
        .ok_or_else(|| "No playable audio track found".to_string())?
        .clone();

    let params = &track.codec_params;
    let sample_rate = params.sample_rate.unwrap_or(44_100);
    let channels = params.channels.map(|c| c.count()).unwrap_or(2);
    let bit_depth = params.bits_per_sample.unwrap_or(16);
    let duration_sec = match (params.n_frames, params.time_base) {
        (Some(frames), Some(tb)) => {
            let t = tb.calc_time(frames);
            t.seconds as f64 + t.frac
        }
        (Some(frames), None) => frames as f64 / sample_rate as f64,
        _ => 0.0,
    };
    let bitrate_kbps = hint_kbps.or_else(|| {
        if duration_sec > 1.0 && file_len > 0 {
            Some(((file_len as f64 * 8.0) / duration_sec / 1000.0).round() as u32)
        } else {
            None
        }
    });

    let decoder = symphonia::default::get_codecs()
        .make(params, &DecoderOptions::default())
        .map_err(|e| format!("Audio codec init failed: {e}"))?;

    let opened = open_backend(device_id, sample_rate, channels, bit_depth, bit_perfect)?;

    let resampler = if opened.out_rate != sample_rate {
        FftFixedInOut::<f32>::new(sample_rate as usize, opened.out_rate as usize, 1024, channels).ok()
    } else {
        None
    };

    let st_snap = shared.lock().clone();
    let bit_exact = opened.used_exclusive
        && opened.out_rate == sample_rate
        && st_snap.volume >= 0.999
        && !st_snap.muted;
    let telemetry = AudioTelemetry {
        codec: Some(codec_label(params.codec).to_string()),
        sample_rate_hz: Some(sample_rate),
        bit_depth: Some(bit_depth),
        bitrate_kbps,
        channels: Some(channels as u32),
        output_sample_rate_hz: Some(opened.out_rate),
        output_bit_depth: Some(opened.out_bits),
        output_device: Some(opened.device_name),
        wasapi_mode: opened.mode_label,
        bit_exact,
    };

    let mut sess = ActiveSession {
        generation,
        format,
        decoder,
        track_id: track.id,
        src_rate: sample_rate,
        src_channels: channels,
        time_base: params.time_base,
        duration_sec,
        backend: opened.backend,
        out_rate: opened.out_rate,
        out_channels: opened.out_channels,
        out_bits: opened.out_bits,
        out_float: opened.out_float,
        exclusive: opened.used_exclusive,
        resampler,
        resample_in: vec![Vec::new(); channels],
        pcm_queue: VecDeque::with_capacity(65536),
        paused: !autoplay,
        frames_written: 0,
        seek_base_sec: 0.0,
        volume: st_snap.volume,
        muted: st_snap.muted,
    };

    sync_output_volume_mute(&mut sess);

    if start_sec > 0.01 {
        let _ = seek_session_accurate(&mut sess, start_sec);
    } else {
        prime_session_pcm(&mut sess);
    }

    if autoplay {
        backend_start(&sess.backend)?;
    }

    Ok((sess, telemetry))
}

fn session_live_position_sec(s: &ActiveSession) -> f64 {
    let padding = backend_current_padding(&s.backend, s.exclusive);
    let played_frames = s.frames_written.saturating_sub(padding);
    (s.seek_base_sec + (played_frames as f64 / s.out_rate.max(1) as f64)).max(0.0)
}

fn time_from_ts(time_base: Option<TimeBase>, fallback_rate: u32, ts: u64) -> f64 {
    if let Some(tb) = time_base {
        let t = tb.calc_time(ts);
        t.seconds as f64 + t.frac
    } else {
        ts as f64 / fallback_rate.max(1) as f64
    }
}

fn push_channels_to_queue(s: &mut ActiveSession, samples_by_ch: Vec<Vec<f32>>) {
    if let Some(ref mut rs) = s.resampler {
        for (ch_idx, ch_data) in samples_by_ch.into_iter().enumerate() {
            if ch_idx < s.resample_in.len() {
                s.resample_in[ch_idx].extend_from_slice(&ch_data);
            }
        }
        let chunk_in = rs.input_frames_next();
        while s.resample_in.iter().all(|c| c.len() >= chunk_in) {
            let block: Vec<Vec<f32>> = s
                .resample_in
                .iter_mut()
                .map(|c| c.drain(..chunk_in).collect())
                .collect();
            if let Ok(out_ch) = rs.process(&block, None) {
                let frames = out_ch.first().map(|v| v.len()).unwrap_or(0);
                for f in 0..frames {
                    for c in 0..s.out_channels {
                        let src_c = c.min(out_ch.len().saturating_sub(1));
                        s.pcm_queue.push_back(out_ch[src_c][f]);
                    }
                }
            }
        }
    } else {
        let frames = samples_by_ch.first().map(|v| v.len()).unwrap_or(0);
        for f in 0..frames {
            for c in 0..s.out_channels {
                let src_c = c.min(samples_by_ch.len().saturating_sub(1));
                s.pcm_queue.push_back(samples_by_ch[src_c][f]);
            }
        }
    }
}

fn prime_session_pcm(s: &mut ActiveSession) {
    let prime_frames = (s.out_rate as usize / 16).max(1024);
    let prime_samples = prime_frames * s.out_channels.max(1);
    let mut packets = 0usize;
    while s.pcm_queue.len() < prime_samples && packets < 32 {
        packets += 1;
        match decode_next_packet(s) {
            Ok(Some((samples_by_ch, _, _))) => push_channels_to_queue(s, samples_by_ch),
            _ => break,
        }
    }
}

fn seek_session_accurate(s: &mut ActiveSession, target_sec: f64) -> f64 {
    let clamped = target_sec.max(0.0);
    let seek_res = s.format.seek(
        SeekMode::Accurate,
        SeekTo::Time {
            time: Time::from(clamped),
            track_id: Some(s.track_id),
        },
    );
    s.decoder.reset();
    s.pcm_queue.clear();
    for ch in &mut s.resample_in {
        ch.clear();
    }
    if s.resampler.is_some() {
        s.resampler = FftFixedInOut::<f32>::new(
            s.src_rate as usize,
            s.out_rate as usize,
            1024,
            s.src_channels.max(1),
        )
        .ok();
    }
    s.frames_written = 0;

    if seek_res.is_err() {
        return s.seek_base_sec;
    }

    // Decode up to target_sec and discard pre-roll samples so playback resumes on exact sample.
    let mut landed_sec = clamped;
    let mut skipped_packets = 0usize;
    while skipped_packets < 600 {
        skipped_packets += 1;
        match decode_next_packet(s) {
            Ok(Some((mut samples_by_ch, pkt_start_sec, pkt_rate))) => {
                let n_frames = samples_by_ch.first().map(|v| v.len()).unwrap_or(0);
                if n_frames == 0 {
                    continue;
                }
                let pkt_dur_sec = n_frames as f64 / pkt_rate.max(1) as f64;
                if pkt_start_sec + pkt_dur_sec <= clamped - 0.0005 {
                    continue;
                }
                if pkt_start_sec < clamped {
                    let skip = (((clamped - pkt_start_sec) * pkt_rate as f64).round() as usize)
                        .min(n_frames);
                    landed_sec = pkt_start_sec + (skip as f64 / pkt_rate.max(1) as f64);
                    if skip > 0 {
                        for ch in &mut samples_by_ch {
                            if skip < ch.len() {
                                ch.drain(..skip);
                            } else {
                                ch.clear();
                            }
                        }
                    }
                } else {
                    landed_sec = pkt_start_sec;
                }
                if samples_by_ch.first().is_some_and(|v| !v.is_empty()) {
                    push_channels_to_queue(s, samples_by_ch);
                }
                break;
            }
            Ok(None) => {
                landed_sec = s.duration_sec.min(clamped);
                break;
            }
            Err(_) => break,
        }
    }

    s.seek_base_sec = landed_sec;
    prime_session_pcm(s);
    landed_sec
}

fn pump_audio_frames(s: &mut ActiveSession) -> Result<bool, String> {
    let available = backend_available_frames(&s.backend, s.exclusive)?;
    if available == 0 {
        return Ok(true);
    }

    let needed_samples = available * s.out_channels;
    let mut eof = false;

    while s.pcm_queue.len() < needed_samples {
        match decode_next_packet(s)? {
            Some((samples_by_ch, _, _)) => push_channels_to_queue(s, samples_by_ch),
            None => {
                eof = true;
                break;
            }
        }
    }

    let avail_frames = s.pcm_queue.len() / s.out_channels;
    let write_frames = avail_frames.min(available);
    if write_frames == 0 {
        return Ok(!eof);
    }

    backend_write_samples(s, write_frames)?;
    Ok(true)
}

fn decode_next_packet(s: &mut ActiveSession) -> Result<Option<(Vec<Vec<f32>>, f64, u32)>, String> {
    loop {
        let packet = match s.format.next_packet() {
            Ok(p) => p,
            Err(SymphoniaError::IoError(ref e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => {
                return Ok(None);
            }
            Err(SymphoniaError::ResetRequired) => {
                s.decoder.reset();
                continue;
            }
            Err(e) => return Err(format!("Audio packet error: {e}")),
        };
        if packet.track_id() != s.track_id {
            continue;
        }
        let pkt_start_sec = time_from_ts(s.time_base, s.src_rate, packet.ts());
        match s.decoder.decode(&packet) {
            Ok(decoded) => {
                let spec = *decoded.spec();
                let frames = decoded.frames();
                let mut sample_buf = SampleBuffer::<f32>::new(frames as u64, spec);
                sample_buf.copy_interleaved_ref(decoded);
                let interleaved = sample_buf.samples();
                let ch_count = spec.channels.count().max(1);
                let mut per_ch = vec![Vec::with_capacity(frames); ch_count];
                for chunk in interleaved.chunks(ch_count) {
                    for (ci, val) in chunk.iter().enumerate() {
                        per_ch[ci].push(*val);
                    }
                }
                return Ok(Some((per_ch, pkt_start_sec, spec.rate)));
            }
            Err(SymphoniaError::DecodeError(_)) => continue,
            Err(SymphoniaError::ResetRequired) => {
                s.decoder.reset();
                continue;
            }
            Err(e) => return Err(format!("Decode error: {e}")),
        }
    }
}

const ALIGN_HOP_MS: f64 = 10.0;
const ALIGN_WIN_MS: f64 = 40.0;
const ALIGN_MAX_SEC: f64 = 45.0;
const ALIGN_MAX_LAG_SEC: f64 = 12.0;
const ALIGN_MIN_OVERLAP_SEC: f64 = 3.0;
const ALIGN_MIN_CONFIDENCE: f64 = 0.45;

fn measure_alignment_offset_ms(
    ref_mp4_bytes: &[u8],
    addon_path: &PathBuf,
    addon_ext: Option<&str>,
) -> Option<i64> {
    let ref_mss = MediaSourceStream::new(Box::new(Cursor::new(ref_mp4_bytes.to_vec())), Default::default());
    let ref_env = decode_envelope_from_mss(ref_mss, Some("m4a"), ALIGN_MAX_SEC).ok()?;
    let addon_file = File::open(addon_path).ok()?;
    let addon_mss = MediaSourceStream::new(Box::new(addon_file), Default::default());
    let addon_env = decode_envelope_from_mss(addon_mss, addon_ext, ALIGN_MAX_SEC).ok()?;
    cross_correlate_envelopes(&ref_env, &addon_env, ALIGN_HOP_MS, ALIGN_MAX_LAG_SEC)
}

fn decode_envelope_from_mss(
    mss: MediaSourceStream,
    hint_ext: Option<&str>,
    max_sec: f64,
) -> Result<Vec<f32>, String> {
    let mut hint = Hint::new();
    if let Some(ext) = hint_ext {
        hint.with_extension(ext);
    }
    let probed = symphonia::default::get_probe()
        .format(&hint, mss, &FormatOptions::default(), &MetadataOptions::default())
        .map_err(|e| format!("probe failed: {e}"))?;
    let mut format = probed.format;
    let track = format
        .default_track()
        .ok_or_else(|| "no audio track".to_string())?
        .clone();
    let sample_rate = track.codec_params.sample_rate.unwrap_or(44_100);
    let max_samples = (sample_rate as f64 * max_sec).round() as usize;
    let mut decoder = symphonia::default::get_codecs()
        .make(&track.codec_params, &DecoderOptions::default())
        .map_err(|e| format!("decoder failed: {e}"))?;

    let mut mono = Vec::with_capacity(max_samples.min(2_200_000));
    while mono.len() < max_samples {
        let packet = match format.next_packet() {
            Ok(p) => p,
            Err(SymphoniaError::IoError(ref e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(SymphoniaError::ResetRequired) => {
                decoder.reset();
                continue;
            }
            Err(_) => break,
        };
        if packet.track_id() != track.id {
            continue;
        }
        match decoder.decode(&packet) {
            Ok(decoded) => {
                let spec = *decoded.spec();
                let frames = decoded.frames();
                let mut buf = SampleBuffer::<f32>::new(frames as u64, spec);
                buf.copy_interleaved_ref(decoded);
                let ch = spec.channels.count().max(1);
                for frame in buf.samples().chunks(ch) {
                    if mono.len() >= max_samples {
                        break;
                    }
                    let sum: f32 = frame.iter().copied().sum();
                    mono.push(sum / ch as f32);
                }
            }
            Err(SymphoniaError::DecodeError(_)) => continue,
            Err(SymphoniaError::ResetRequired) => {
                decoder.reset();
                continue;
            }
            Err(_) => break,
        }
    }

    Ok(compute_energy_envelope(&mono, sample_rate as f64, ALIGN_HOP_MS, ALIGN_WIN_MS))
}

fn compute_energy_envelope(samples: &[f32], sample_rate: f64, hop_ms: f64, win_ms: f64) -> Vec<f32> {
    let hop_samples = (sample_rate * (hop_ms / 1000.0)).round().max(1.0) as usize;
    let win_samples = ((sample_rate * (win_ms / 1000.0)).round() as usize).max(hop_samples);
    if samples.len() <= win_samples {
        return Vec::new();
    }
    let num_frames = (samples.len() - win_samples) / hop_samples;
    let mut env = Vec::with_capacity(num_frames);
    for i in 0..num_frames {
        let start = i * hop_samples;
        let end = (start + win_samples).min(samples.len());
        let len = (end - start).max(1) as f64;
        let sum_sq: f64 = samples[start..end].iter().map(|&v| (v as f64) * (v as f64)).sum();
        env.push((sum_sq / len).sqrt() as f32);
    }
    env
}

fn cross_correlate_envelopes(
    source_env: &[f32],
    target_env: &[f32],
    hop_ms: f64,
    max_lag_sec: f64,
) -> Option<i64> {
    if source_env.is_empty() || target_env.is_empty() {
        return None;
    }
    let max_lag_frames = (max_lag_sec * 1000.0 / hop_ms).round() as isize;
    let min_overlap_frames = (ALIGN_MIN_OVERLAP_SEC * 1000.0 / hop_ms).round() as isize;
    let n = source_env.len() as isize;
    let m = target_env.len() as isize;
    let min_lag = (-max_lag_frames).max(-(n - min_overlap_frames));
    let max_lag = max_lag_frames.min(m - min_overlap_frames);
    if min_lag >= max_lag {
        return None;
    }

    let cross_terms = cross_terms_by_lag(source_env, target_env);

    let mut src_prefix = vec![0.0f64; source_env.len() + 1];
    let mut src_sq_prefix = vec![0.0f64; source_env.len() + 1];
    for (i, &val) in source_env.iter().enumerate() {
        let v = val as f64;
        src_prefix[i + 1] = src_prefix[i] + v;
        src_sq_prefix[i + 1] = src_sq_prefix[i] + v * v;
    }
    let mut tgt_prefix = vec![0.0f64; target_env.len() + 1];
    let mut tgt_sq_prefix = vec![0.0f64; target_env.len() + 1];
    for (i, &val) in target_env.iter().enumerate() {
        let v = val as f64;
        tgt_prefix[i + 1] = tgt_prefix[i] + v;
        tgt_sq_prefix[i + 1] = tgt_sq_prefix[i] + v * v;
    }

    let mut best_lag = 0isize;
    let mut best_corr = -1.0f64;

    for lag in min_lag..=max_lag {
        let src_start = (-lag).max(0) as usize;
        let tgt_start = lag.max(0) as usize;
        let overlap_len = ((source_env.len() - src_start).min(target_env.len() - tgt_start)) as isize;
        if overlap_len < min_overlap_frames {
            continue;
        }
        let overlap = overlap_len as usize;
        let sum_src = src_prefix[src_start + overlap] - src_prefix[src_start];
        let sum_tgt = tgt_prefix[tgt_start + overlap] - tgt_prefix[tgt_start];
        let sum_src_sq = src_sq_prefix[src_start + overlap] - src_sq_prefix[src_start];
        let sum_tgt_sq = tgt_sq_prefix[tgt_start + overlap] - tgt_sq_prefix[tgt_start];

        let cross_idx = (lag + n - 1) as usize;
        let num = cross_terms[cross_idx] - sum_src * sum_tgt / (overlap as f64);
        let den_src = sum_src_sq - sum_src * sum_src / (overlap as f64);
        let den_tgt = sum_tgt_sq - sum_tgt * sum_tgt / (overlap as f64);
        let denom = (den_src * den_tgt).sqrt();
        if denom > 1e-6 {
            let r = num / denom;
            if r > best_corr {
                best_corr = r;
                best_lag = lag;
            }
        }
    }

    if best_corr < ALIGN_MIN_CONFIDENCE || best_lag == min_lag || best_lag == max_lag {
        return None;
    }
    Some((best_lag as f64 * hop_ms).round() as i64)
}

fn cross_terms_by_lag(source: &[f32], target: &[f32]) -> Vec<f64> {
    let n = source.len();
    let m = target.len();
    let mut fft_len = 1usize;
    while fft_len < n + m {
        fft_len <<= 1;
    }
    let mut src_re = vec![0.0f64; fft_len];
    let mut src_im = vec![0.0f64; fft_len];
    let mut tgt_re = vec![0.0f64; fft_len];
    let mut tgt_im = vec![0.0f64; fft_len];
    for (i, &v) in source.iter().enumerate() {
        src_re[i] = v as f64;
    }
    for (i, &v) in target.iter().enumerate() {
        tgt_re[i] = v as f64;
    }
    fft_radix2(&mut src_re, &mut src_im, false);
    fft_radix2(&mut tgt_re, &mut tgt_im, false);
    for i in 0..fft_len {
        let a = src_re[i];
        let b = -src_im[i];
        let c = tgt_re[i];
        let d = tgt_im[i];
        src_re[i] = a * c - b * d;
        src_im[i] = a * d + b * c;
    }
    fft_radix2(&mut src_re, &mut src_im, true);
    let mut out = vec![0.0f64; n + m - 1];
    for lag in -((n as isize) - 1)..(m as isize) {
        let bin = lag.rem_euclid(fft_len as isize) as usize;
        out[(lag + (n as isize) - 1) as usize] = src_re[bin];
    }
    out
}

fn fft_radix2(re: &mut [f64], im: &mut [f64], inverse: bool) {
    let n = re.len();
    let mut j = 0usize;
    for i in 1..n {
        let mut bit = n >> 1;
        while (j & bit) != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2usize;
    while len <= n {
        let angle = 2.0 * PI / (len as f64) * if inverse { 1.0 } else { -1.0 };
        let step_re = angle.cos();
        let step_im = angle.sin();
        for start in (0..n).step_by(len) {
            let mut w_re = 1.0;
            let mut w_im = 0.0;
            for k in 0..(len / 2) {
                let even = start + k;
                let odd = even + len / 2;
                let odd_re = re[odd] * w_re - im[odd] * w_im;
                let odd_im = re[odd] * w_im + im[odd] * w_re;
                let even_re = re[even];
                let even_im = im[even];
                re[even] = even_re + odd_re;
                im[even] = even_im + odd_im;
                re[odd] = even_re - odd_re;
                im[odd] = even_im - odd_im;
                let next_re = w_re * step_re - w_im * step_im;
                w_im = w_re * step_im + w_im * step_re;
                w_re = next_re;
            }
        }
        len <<= 1;
    }
    if inverse {
        let inv = 1.0 / (n as f64);
        for i in 0..n {
            re[i] *= inv;
            im[i] *= inv;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn synthetic_track(len: usize, shift: isize) -> Vec<f32> {
        let mut out = vec![0.05f32; len];
        for i in 0..len {
            let t = i as isize - shift;
            if t >= 0 {
                let p = (t as f32) * 0.01;
                let pulse = if (t % 50) < 10 { 0.85 } else { 0.1 };
                out[i] = (pulse + 0.3 * (p * 1.7).sin().abs()).min(1.0);
            }
        }
        out
    }

    #[test]
    fn envelope_alignment_finds_positive_and_negative_offsets() {
        let src = synthetic_track(2500, 300); // beats start at 3.0s
        let tgt_earlier = synthetic_track(2500, 50); // target starts 2.5s earlier -> offset = -2500ms
        let tgt_later = synthetic_track(2500, 540); // target starts 2.4s later -> offset = +2400ms
        assert_eq!(
            cross_correlate_envelopes(&src, &tgt_earlier, ALIGN_HOP_MS, ALIGN_MAX_LAG_SEC),
            Some(-2500)
        );
        assert_eq!(
            cross_correlate_envelopes(&src, &tgt_later, ALIGN_HOP_MS, ALIGN_MAX_LAG_SEC),
            Some(2400)
        );
        assert_eq!(
            cross_correlate_envelopes(&src, &src, ALIGN_HOP_MS, ALIGN_MAX_LAG_SEC),
            Some(0)
        );
    }

    #[test]
    fn envelope_alignment_rejects_flat_signals() {
        let flat = vec![0.2f32; 1200];
        let src = synthetic_track(1200, 100);
        assert_eq!(
            cross_correlate_envelopes(&src, &flat, ALIGN_HOP_MS, ALIGN_MAX_LAG_SEC),
            None
        );
    }
}
