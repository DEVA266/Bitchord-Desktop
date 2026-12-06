mod addons;
mod audio;
mod discord;
mod lyrics;
mod spotify;
mod stats_sync;
mod storage;
mod win_os;
mod yt_auth;

use serde_json::{json, Value};
use std::sync::Arc;
use tauri::{AppHandle, Emitter, Manager, State};

use crate::addons::AddonService;
use crate::audio::{AudioDeviceInfo, AudioEngine, AudioPlaybackState};
use crate::discord::DiscordService;
use crate::spotify::SpotifyService;
use crate::stats_sync::{RecordSampleInput, StatsAndSyncService};
use crate::storage::{
    ensure_dirs, load_config_json, load_desktop_settings, load_saved_playback, patch_config_json,
    save_desktop_settings, save_playback, DesktopSettings,
};
use crate::win_os::{apply_window_backdrop, handle_close_request, setup_tray, SmtcController};
use crate::yt_auth::YtService;

pub(crate) struct AppState {
    http: reqwest::Client,
    addons: AddonService,
    pub(crate) yt: Arc<YtService>,
    spotify: Arc<SpotifyService>,
    discord: DiscordService,
    audio: AudioEngine,
    pub(crate) stats_sync: StatsAndSyncService,
    smtc: SmtcController,
}

fn ok_resp(id: &str, result: Value) -> Value {
    json!({
        "channel": "bitchord-bridge",
        "protocol": 1,
        "direction": "to-page",
        "id": id,
        "ok": true,
        "result": result,
    })
}

fn err_resp(id: &str, code: &str, message: impl Into<String>) -> Value {
    json!({
        "channel": "bitchord-bridge",
        "protocol": 1,
        "direction": "to-page",
        "id": id,
        "ok": false,
        "error": { "code": code, "message": message.into() },
    })
}

#[tauri::command]
async fn bridge_call(app: AppHandle, state: State<'_, AppState>, request: Value) -> Result<Value, String> {
    let id = request.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string();
    let method = request.get("method").and_then(|v| v.as_str()).unwrap_or("");
    let params = request.get("params").cloned().unwrap_or_else(|| json!({}));

    let resp = match method {
        "ping" => ok_resp(
            &id,
            json!({
                "version": env!("CARGO_PKG_VERSION"),
                "protocol": 1,
                "browser": "chromium",
                "capabilities": ["yt", "yt.auth", "yt.stats", "addon", "lyrics", "spotify", "discord"],
            }),
        ),
        "addon.fetch" => match state.addons.fetch(params).await {
            Ok(v) => ok_resp(&id, v),
            Err(e) => err_resp(&id, e.code, e.message),
        },
        "addon.checkAuth" => {
            let url = params.get("url").and_then(|v| v.as_str()).unwrap_or("");
            match state.addons.check_auth(url).await {
                Ok(v) => ok_resp(&id, v),
                Err(e) => err_resp(&id, e.code, e.message),
            }
        }
        "addon.loadSources" => ok_resp(&id, state.addons.load_sources()),
        "addon.saveSources" => {
            let sources = params
                .get("sources")
                .and_then(|v| v.as_array())
                .cloned()
                .unwrap_or_default();
            match state.addons.save_sources(sources) {
                Ok(v) => ok_resp(&id, v),
                Err(e) => err_resp(&id, e.code, e.message),
            }
        }
        "yt.fetch" => match state.yt.yt_fetch(params).await {
            Ok(v) => ok_resp(&id, v),
            Err(e) => err_resp(&id, e.code, e.message),
        },
        "yt.authState" => {
            let refresh = params.get("refresh").and_then(|v| v.as_bool()).unwrap_or(false);
            let s = state.yt.auth_state(refresh).await;
            ok_resp(&id, serde_json::to_value(s).unwrap_or_else(|_| json!({})))
        }
        "yt.selectChannel" => {
            let channel_id = params.get("channelId").and_then(|v| v.as_str()).unwrap_or("");
            let s = state.yt.select_channel(channel_id).await;
            let val = serde_json::to_value(s).unwrap_or_else(|_| json!({}));
            let _ = app.emit("bitchord-bridge:event", json!({ "event": "yt.authState", "data": val }));
            ok_resp(&id, val)
        }
        "yt.setConnected" => {
            let connected = params.get("connected").and_then(|v| v.as_bool()).unwrap_or(false);
            let s = state.yt.set_connected(connected).await;
            let val = serde_json::to_value(s).unwrap_or_else(|_| json!({}));
            let _ = app.emit("bitchord-bridge:event", json!({ "event": "yt.authState", "data": val }));
            ok_resp(&id, val)
        }
        "lyrics.fetch" => match lyrics::lyrics_fetch(&state.http, params).await {
            Ok(v) => ok_resp(&id, v),
            Err((code, msg)) => err_resp(&id, code, msg),
        },
        "lyrics.permissions" => {
            let origins: Vec<String> = params
                .get("origins")
                .and_then(|v| v.as_array())
                .map(|arr| arr.iter().filter_map(|x| x.as_str().map(String::from)).collect())
                .unwrap_or_default();
            ok_resp(&id, json!({ "granted": lyrics::granted_origins(&origins) }))
        }
        "lyrics.requestPermissions" => ok_resp(&id, json!({})),
        "spotify.authState" => {
            let refresh = params.get("refresh").and_then(|v| v.as_bool()).unwrap_or(false);
            ok_resp(&id, state.spotify.auth_state(refresh).await)
        }
        "spotify.setConnected" => {
            let connected = params.get("connected").and_then(|v| v.as_bool()).unwrap_or(false);
            let s = state.spotify.set_connected(connected).await;
            let _ = app.emit("bitchord-bridge:event", json!({ "event": "spotify.authState", "data": s }));
            ok_resp(&id, s)
        }
        "spotify.signIn" => match state.spotify.open_sign_in(&app) {
            Ok(()) => ok_resp(&id, json!({})),
            Err(e) => err_resp(&id, "internal", e),
        },
        "spotify.playlists" => {
            let offset = params.get("offset").and_then(|v| v.as_u64()).unwrap_or(0);
            match state.spotify.playlists(offset).await {
                Ok(v) => ok_resp(&id, v),
                Err(e) => err_resp(&id, e.code, e.message),
            }
        }
        "spotify.tracks" => {
            let pid = params.get("playlistId").and_then(|v| v.as_str()).unwrap_or("");
            let offset = params.get("offset").and_then(|v| v.as_u64()).unwrap_or(0);
            match state.spotify.tracks(pid, offset).await {
                Ok(v) => ok_resp(&id, v),
                Err(e) => err_resp(&id, e.code, e.message),
            }
        }
        "spotify.playlist" => {
            let pid = params.get("playlistId").and_then(|v| v.as_str()).unwrap_or("");
            match state.spotify.playlist_info(pid).await {
                Ok(v) => ok_resp(&id, v),
                Err(e) => err_resp(&id, e.code, e.message),
            }
        }
        "spotify.searchTracks" => {
            let q = params.get("query").and_then(|v| v.as_str()).unwrap_or("");
            match state.spotify.search_tracks(q).await {
                Ok(v) => ok_resp(&id, v),
                Err(e) => err_resp(&id, e.code, e.message),
            }
        }
        "spotify.canvas" => {
            let tid = params.get("trackId").and_then(|v| v.as_str()).unwrap_or("");
            match state.spotify.canvas(tid).await {
                Ok(v) => ok_resp(&id, v),
                Err(e) => err_resp(&id, e.code, e.message),
            }
        }
        "discord.state" => ok_resp(&id, state.discord.state_json()),
        "discord.connect" => {
            let s = state.discord.connect();
            let _ = app.emit("bitchord-bridge:event", json!({ "event": "discord.state", "data": s }));
            ok_resp(&id, s)
        }
        "discord.disconnect" => {
            let s = state.discord.disconnect();
            let _ = app.emit("bitchord-bridge:event", json!({ "event": "discord.state", "data": s }));
            ok_resp(&id, s)
        }
        "discord.setEnabled" => {
            let enabled = params.get("enabled").and_then(|v| v.as_bool()).unwrap_or(false);
            let s = state.discord.set_enabled(enabled);
            let _ = app.emit("bitchord-bridge:event", json!({ "event": "discord.state", "data": s }));
            ok_resp(&id, s)
        }
        "discord.presence" => {
            let track = params.get("track").filter(|v| !v.is_null()).cloned();
            let options = params.get("options").cloned().unwrap_or_else(|| json!({}));
            match state.discord.update_presence(track, options) {
                Ok(()) => ok_resp(&id, json!({})),
                Err(e) => err_resp(&id, "internal", e),
            }
        }
        other => err_resp(
            &id,
            "unsupported",
            format!("{other} is not supported on {}", std::env::consts::OS),
        ),
    };

    Ok(resp)
}

#[tauri::command]
async fn yt_open_sign_in(
    app: AppHandle,
    state: State<'_, AppState>,
    add_account: bool,
    login_hint: Option<String>,
) -> Result<(), String> {
    let hint = login_hint.or_else(|| state.stats_sync.linked_email());
    state.yt.open_sign_in(&app, add_account, hint)
}

#[tauri::command]
async fn yt_sign_out(app: AppHandle, state: State<'_, AppState>) -> Result<Value, String> {
    state.yt.sign_out();
    let s = state.yt.auth_state(false).await;
    let val = serde_json::to_value(s).unwrap_or_else(|_| json!({}));
    let _ = app.emit("bitchord-bridge:event", json!({ "event": "yt.authState", "data": val }));
    Ok(val)
}

#[tauri::command]
fn desktop_settings_get() -> DesktopSettings {
    load_desktop_settings()
}

#[tauri::command]
fn desktop_settings_set(change: Value) -> Result<DesktopSettings, String> {
    let mut current = load_desktop_settings();
    if let Some(v) = change.get("closeToTray").and_then(|v| v.as_bool()) {
        current.close_to_tray = v;
    }
    if let Some(v) = change.get("bitPerfect").and_then(|v| v.as_bool()) {
        current.bit_perfect = v;
    }
    if let Some(v) = change.get("outputDeviceId") {
        current.output_device_id = v.as_str().map(|s| s.to_string());
    }
    save_desktop_settings(&current).map_err(|e| e.to_string())?;
    Ok(current)
}

#[tauri::command]
fn desktop_config_get() -> Value {
    load_config_json()
}

#[tauri::command]
fn desktop_config_set(patch: Value) -> Result<Value, String> {
    patch_config_json(patch).map_err(|e| e.to_string())
}

#[tauri::command]
fn desktop_playback_get() -> Option<Value> {
    load_saved_playback()
}

#[tauri::command]
fn desktop_playback_set(playback_state: Value) -> Result<Option<Value>, String> {
    save_playback(&playback_state).map_err(|e| e.to_string())?;
    Ok(Some(playback_state))
}

#[tauri::command]
fn desktop_app_root() -> String {
    storage::app_data_root().to_string_lossy().into_owned()
}

#[tauri::command]
fn smtc_update(
    state: State<'_, AppState>,
    title: String,
    artist: String,
    album: Option<String>,
    artwork_url: Option<String>,
    playing: bool,
) {
    state
        .smtc
        .update(&title, &artist, album.as_deref(), artwork_url.as_deref(), playing);
}

#[tauri::command]
fn audio_list_devices(state: State<'_, AppState>) -> Vec<AudioDeviceInfo> {
    state.audio.list_devices()
}

#[tauri::command]
fn audio_get_state(state: State<'_, AppState>) -> AudioPlaybackState {
    state.audio.get_state()
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
async fn audio_load(
    state: State<'_, AppState>,
    url: String,
    transport: Option<String>,
    codec_hint: Option<String>,
    kbps_hint: Option<u32>,
    start_sec: f64,
    autoplay: bool,
    reference_url: Option<String>,
    video_id: Option<String>,
) -> Result<AudioPlaybackState, String> {
    state
        .audio
        .load_url(
            &url,
            transport.as_deref(),
            codec_hint.as_deref(),
            kbps_hint,
            start_sec,
            autoplay,
            reference_url.as_deref(),
            video_id.as_deref(),
        )
        .await
}

#[tauri::command]
async fn audio_measure_alignment(
    state: State<'_, AppState>,
    url: String,
    transport: Option<String>,
    codec_hint: Option<String>,
    reference_url: String,
    video_id: Option<String>,
) -> Result<Option<i64>, String> {
    Ok(state
        .audio
        .measure_alignment(
            &url,
            transport.as_deref(),
            codec_hint.as_deref(),
            &reference_url,
            video_id.as_deref(),
        )
        .await)
}

#[tauri::command]
async fn audio_set_paused(state: State<'_, AppState>, paused: bool) -> Result<AudioPlaybackState, String> {
    Ok(state.audio.set_paused(paused).await)
}

#[tauri::command]
async fn audio_seek(state: State<'_, AppState>, seconds: f64) -> Result<AudioPlaybackState, String> {
    Ok(state.audio.seek(seconds).await)
}

#[tauri::command]
fn audio_set_volume(state: State<'_, AppState>, volume: f32) {
    state.audio.set_volume(volume);
}

#[tauri::command]
fn audio_set_muted(state: State<'_, AppState>, muted: bool) {
    state.audio.set_muted(muted);
}

#[tauri::command]
fn audio_stop(state: State<'_, AppState>) {
    state.audio.stop();
}

#[tauri::command]
fn replay_record_sample(state: State<'_, AppState>, sample: RecordSampleInput) {
    state.stats_sync.record_sample(sample);
}

#[tauri::command]
fn replay_stop_recorder(state: State<'_, AppState>) {
    state.stats_sync.stop_recorder();
}

#[tauri::command]
fn replay_summary(state: State<'_, AppState>, period: String) -> Value {
    state.stats_sync.summary(&period)
}

#[tauri::command]
fn replay_export_backup(state: State<'_, AppState>) -> Result<String, String> {
    state.stats_sync.export_backup_json()
}

#[tauri::command]
fn replay_import_backup(state: State<'_, AppState>, json_text: String) -> Result<Value, String> {
    state.stats_sync.import_backup_json(&json_text)
}

#[tauri::command]
fn replay_detect_sync_folders(state: State<'_, AppState>) -> Vec<String> {
    state.stats_sync.detect_sync_folders()
}

#[tauri::command]
fn replay_sync_folder(state: State<'_, AppState>, folder_path: String) -> Result<Value, String> {
    state.stats_sync.sync_with_folder(&folder_path)
}

#[tauri::command]
fn replay_merge_pc_into_phone(
    state: State<'_, AppState>,
    json_text: String,
    full_history: bool,
    save_to_folder: Option<String>,
) -> Result<Value, String> {
    state
        .stats_sync
        .merge_pc_into_phone_backup(&json_text, full_history, save_to_folder.as_deref())
}

#[tauri::command]
fn replay_sync_phone_in_folder(
    state: State<'_, AppState>,
    folder_path: String,
    full_history: bool,
) -> Result<Value, String> {
    state
        .stats_sync
        .auto_sync_latest_phone_backup_in_folder(&folder_path, full_history)
}

#[tauri::command]
async fn open_external_url(url: String) -> Result<(), String> {
    stats_sync::open_external_url_in_browser(&url)
}

#[tauri::command]
fn drive_state(state: State<'_, AppState>) -> Value {
    state.stats_sync.drive_state()
}

#[tauri::command]
fn drive_set_options(
    state: State<'_, AppState>,
    frequency: Option<String>,
    device_name: Option<String>,
    custom_client_id: Option<String>,
    custom_client_secret: Option<String>,
    scope_mode: Option<String>,
    sync_folder: Option<String>,
    include_peer_stats: Option<bool>,
) -> Value {
    state.stats_sync.set_drive_options(
        frequency,
        device_name,
        custom_client_id,
        custom_client_secret,
        scope_mode,
        sync_folder,
        include_peer_stats,
    )
}

#[tauri::command]
async fn drive_connect(app: AppHandle, state: State<'_, AppState>) -> Result<Value, String> {
    state.stats_sync.connect_drive_oauth(&app).await
}

#[tauri::command]
fn drive_disconnect(state: State<'_, AppState>) -> Value {
    state.stats_sync.disconnect_drive()
}

#[tauri::command]
async fn drive_sync_now(app: AppHandle, state: State<'_, AppState>, push: bool) -> Result<Value, String> {
    state.stats_sync.sync_now(&app, push).await
}

#[tauri::command]
async fn drive_devices(state: State<'_, AppState>) -> Result<Value, String> {
    let devs = state.stats_sync.list_devices_command().await?;
    Ok(serde_json::to_value(devs).unwrap_or_else(|_| json!([])))
}

#[tauri::command]
async fn window_control(app: AppHandle, action: String) -> Result<Value, String> {
    let w = app
        .get_webview_window("main")
        .ok_or_else(|| "Main window not found".to_string())?;
    match action.as_str() {
        "minimize" => {
            let _ = w.minimize();
        }
        "maximize" => {
            if w.is_maximized().unwrap_or(false) {
                let _ = w.unmaximize();
            } else {
                let _ = w.maximize();
            }
        }
        "close" => {
            if !handle_close_request(&w) {
                let _ = w.close();
                app.exit(0);
            }
        }
        "fullscreen-on" => {
            let _ = w.set_fullscreen(true);
        }
        "fullscreen-off" => {
            let _ = w.set_fullscreen(false);
        }
        _ => {}
    }
    Ok(json!({
        "maximized": w.is_maximized().unwrap_or(false),
        "fullscreen": w.is_fullscreen().unwrap_or(false),
    }))
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let _ = ensure_dirs();

    tauri::Builder::default()
        .setup(|app| {
            let handle = app.handle().clone();
            let http = reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(30))
                .build()
                .expect("shared http");

            app.manage(AppState {
                http,
                addons: AddonService::new(),
                yt: Arc::new(YtService::new()),
                spotify: Arc::new(SpotifyService::new()),
                discord: DiscordService::new(),
                audio: AudioEngine::new(handle.clone()),
                stats_sync: StatsAndSyncService::new(),
                smtc: SmtcController::new(handle.clone()),
            });

            if let Some(main_win) = app.get_webview_window("main") {
                apply_window_backdrop(&main_win);
                let win_clone = main_win.clone();
                main_win.on_window_event(move |event| match event {
                    tauri::WindowEvent::CloseRequested { api, .. } => {
                        if handle_close_request(&win_clone) {
                            api.prevent_close();
                        }
                    }
                    tauri::WindowEvent::Resized(_) => {
                        let _ = win_clone.emit(
                            "bitchord-desktop:window-state",
                            json!({
                                "maximized": win_clone.is_maximized().unwrap_or(false),
                                "fullscreen": win_clone.is_fullscreen().unwrap_or(false),
                            }),
                        );
                    }
                    _ => {}
                });
            }

            let _ = setup_tray(&handle);

            // Daily background ReplaySync scheduler (runs shortly after launch and every 30 min)
            let sync_app = handle.clone();
            tauri::async_runtime::spawn(async move {
                tokio::time::sleep(std::time::Duration::from_secs(15)).await;
                loop {
                    sync_app.state::<AppState>().stats_sync.maybe_run_scheduled_sync(&sync_app).await;
                    tokio::time::sleep(std::time::Duration::from_secs(30 * 60)).await;
                }
            });

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            bridge_call,
            yt_open_sign_in,
            yt_sign_out,
            desktop_settings_get,
            desktop_settings_set,
            desktop_config_get,
            desktop_config_set,
            desktop_playback_get,
            desktop_playback_set,
            desktop_app_root,
            smtc_update,
            audio_list_devices,
            audio_get_state,
            audio_load,
            audio_measure_alignment,
            audio_set_paused,
            audio_seek,
            audio_set_volume,
            audio_set_muted,
            audio_stop,
            replay_record_sample,
            replay_stop_recorder,
            replay_summary,
            replay_export_backup,
            replay_import_backup,
            replay_detect_sync_folders,
            replay_sync_folder,
            replay_merge_pc_into_phone,
            replay_sync_phone_in_folder,
            open_external_url,
            drive_state,
            drive_set_options,
            drive_connect,
            drive_disconnect,
            drive_sync_now,
            drive_devices,
            window_control,
        ])
        .build(tauri::generate_context!())
        .expect("error while building BitChord")
        .run(|_app_handle, _event| {
            #[cfg(target_os = "macos")]
            if let tauri::RunEvent::Reopen { has_visible_windows, .. } = _event {
                if !has_visible_windows {
                    if let Some(w) = _app_handle.get_webview_window("main") {
                        let _ = w.show();
                        let _ = w.unminimize();
                        let _ = w.set_focus();
                    }
                }
            }
        });
}
