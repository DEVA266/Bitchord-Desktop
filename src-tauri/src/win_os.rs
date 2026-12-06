#[cfg(any(windows, target_os = "macos"))]
use parking_lot::Mutex;
#[cfg(target_os = "linux")]
use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(any(windows, target_os = "linux"))]
use std::sync::Arc;
#[cfg(target_os = "macos")]
use souvlaki::{MediaControlEvent, MediaControls, MediaMetadata, MediaPlayback, PlatformConfig};
use tauri::image::Image;
use tauri::menu::{MenuBuilder, MenuItemBuilder};
use tauri::tray::{MouseButton, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, WebviewWindow};
#[cfg(target_os = "macos")]
use window_vibrancy::{apply_vibrancy, NSVisualEffectMaterial, NSVisualEffectState};

use crate::storage::load_desktop_settings;

#[cfg(windows)]
use windows::core::HSTRING;
#[cfg(windows)]
use windows::Foundation::TypedEventHandler;
#[cfg(windows)]
use windows::Media::Playback::MediaPlayer;
#[cfg(windows)]
use windows::Media::{
    MediaPlaybackStatus, MediaPlaybackType, SystemMediaTransportControls,
    SystemMediaTransportControlsButton, SystemMediaTransportControlsButtonPressedEventArgs,
};
#[cfg(windows)]
use windows::Storage::Streams::RandomAccessStreamReference;
#[cfg(windows)]
use windows::Win32::Foundation::HWND;
#[cfg(windows)]
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWINDOWATTRIBUTE};

pub fn apply_window_backdrop(window: &WebviewWindow) {
    #[cfg(windows)]
    {
        if let Ok(hwnd_raw) = window.hwnd() {
            let hwnd = HWND(hwnd_raw.0 as _);
            unsafe {
                // Dark immersive titlebar support (Windows 10 20H1+ & Windows 11)
                let dark: i32 = 1;
                let _ = DwmSetWindowAttribute(
                    hwnd,
                    DWMWINDOWATTRIBUTE(20),
                    &dark as *const i32 as *const _,
                    std::mem::size_of::<i32>() as u32,
                );
                // Windows 11 Mica Alt / Transient backdrop (ignored gracefully on Windows 10)
                let backdrop: i32 = 2; // DWMSBT_MAINWINDOW (Mica)
                let _ = DwmSetWindowAttribute(
                    hwnd,
                    DWMWINDOWATTRIBUTE(38),
                    &backdrop as *const i32 as *const _,
                    std::mem::size_of::<i32>() as u32,
                );
            }
        }
    }
    #[cfg(target_os = "macos")]
    {
        let _ = apply_vibrancy(
            window,
            NSVisualEffectMaterial::UnderWindowBackground,
            Some(NSVisualEffectState::Active),
            None,
        );
    }
    let _ = window;
}

pub fn setup_tray(app: &AppHandle) -> tauri::Result<()> {
    let show = MenuItemBuilder::with_id("show", "Show BitChord").build(app)?;
    let play_pause = MenuItemBuilder::with_id("play_pause", "Play / Pause").build(app)?;
    let next = MenuItemBuilder::with_id("next", "Next Track").build(app)?;
    let prev = MenuItemBuilder::with_id("prev", "Previous Track").build(app)?;
    let quit = MenuItemBuilder::with_id("quit", "Quit BitChord").build(app)?;

    let menu = MenuBuilder::new(app)
        .item(&show)
        .separator()
        .item(&play_pause)
        .item(&next)
        .item(&prev)
        .separator()
        .item(&quit)
        .build()?;

    let icon = Image::from_bytes(include_bytes!("../icons/32x32.png"))?;
    let builder = TrayIconBuilder::with_id("main-tray")
        .icon(icon)
        .tooltip("BitChord")
        .menu(&menu);
    #[cfg(target_os = "macos")]
    let builder = builder.show_menu_on_left_click(true);
    builder
        .on_menu_event(|app, event| match event.id().as_ref() {
            "show" => {
                if let Some(w) = app.get_webview_window("main") {
                    let _ = w.show();
                    let _ = w.unminimize();
                    let _ = w.set_focus();
                }
            }
            "play_pause" => {
                let _ = app.emit("bitchord-playback:thumbar-action", "togglePlay");
            }
            "next" => {
                let _ = app.emit("bitchord-playback:thumbar-action", "next");
            }
            "prev" => {
                let _ = app.emit("bitchord-playback:thumbar-action", "previous");
            }
            "quit" => {
                app.exit(0);
            }
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                ..
            } = event
            {
                let app = tray.app_handle();
                if let Some(w) = app.get_webview_window("main") {
                    let _ = w.show();
                    let _ = w.unminimize();
                    let _ = w.set_focus();
                }
            }
        })
        .build(app)?;

    Ok(())
}

pub fn handle_close_request(window: &WebviewWindow) -> bool {
    if window.label() != "main" {
        return false;
    }
    let settings = load_desktop_settings();
    if settings.close_to_tray {
        let _ = window.hide();
        true
    } else {
        false
    }
}

pub struct SmtcController {
    #[cfg(windows)]
    controls: Arc<Mutex<Option<(MediaPlayer, SystemMediaTransportControls)>>>,
    #[cfg(target_os = "macos")]
    controls: Mutex<Option<MediaControls>>,
    #[cfg(target_os = "linux")]
    mpris_tx: tokio::sync::mpsc::UnboundedSender<MprisUpdate>,
    #[cfg(target_os = "linux")]
    playing_flag: Arc<AtomicBool>,
    #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
    _phantom: (),
}

#[cfg(target_os = "linux")]
struct MprisUpdate {
    title: String,
    artist: String,
    album: Option<String>,
    artwork_url: Option<String>,
    playing: bool,
}

impl SmtcController {
    pub fn new(app: AppHandle) -> Self {
        #[cfg(windows)]
        {
            let controls = Arc::new(Mutex::new(None));
            let controls_clone = Arc::clone(&controls);
            std::thread::spawn(move || {
                if let Ok(player) = MediaPlayer::new() {
                    let _ = player.CommandManager().map(|cm| cm.SetIsEnabled(false));
                    if let Ok(smtc) = player.SystemMediaTransportControls() {
                        let _ = smtc.SetIsEnabled(true);
                        let _ = smtc.SetIsPlayEnabled(true);
                        let _ = smtc.SetIsPauseEnabled(true);
                        let _ = smtc.SetIsNextEnabled(true);
                        let _ = smtc.SetIsPreviousEnabled(true);
                        let app_ev = app.clone();
                        let handler = TypedEventHandler::<
                            SystemMediaTransportControls,
                            SystemMediaTransportControlsButtonPressedEventArgs,
                        >::new(move |_, args| {
                            if let Some(args) = args {
                                if let Ok(btn) = args.Button() {
                                    let action = match btn {
                                        SystemMediaTransportControlsButton::Play
                                        | SystemMediaTransportControlsButton::Pause => Some("togglePlay"),
                                        SystemMediaTransportControlsButton::Next => Some("next"),
                                        SystemMediaTransportControlsButton::Previous => Some("previous"),
                                        _ => None,
                                    };
                                    if let Some(act) = action {
                                        let _ = app_ev.emit("bitchord-playback:thumbar-action", act);
                                    }
                                }
                            }
                            Ok(())
                        });
                        let _ = smtc.ButtonPressed(&handler);
                        *controls_clone.lock() = Some((player, smtc));
                    }
                }
            });
            Self { controls }
        }
        #[cfg(target_os = "macos")]
        {
            let mut controls = MediaControls::new(PlatformConfig {
                dbus_name: "bitchord",
                display_name: "BitChord",
                hwnd: None,
            })
            .ok();
            if let Some(ref mut mc) = controls {
                let app_ev = app.clone();
                let _ = mc.attach(move |event| {
                    let action = match event {
                        MediaControlEvent::Play => Some("play"),
                        MediaControlEvent::Pause | MediaControlEvent::Stop => Some("pause"),
                        MediaControlEvent::Toggle => Some("togglePlay"),
                        MediaControlEvent::Next => Some("next"),
                        MediaControlEvent::Previous => Some("previous"),
                        _ => None,
                    };
                    if let Some(act) = action {
                        let _ = app_ev.emit("bitchord-playback:thumbar-action", act);
                    }
                });
            }
            Self {
                controls: Mutex::new(controls),
            }
        }
        #[cfg(target_os = "linux")]
        {
            let (mpris_tx, mut mpris_rx) = tokio::sync::mpsc::unbounded_channel::<MprisUpdate>();
            let playing_flag = Arc::new(AtomicBool::new(false));
            let playing_for_thread = Arc::clone(&playing_flag);

            std::thread::Builder::new()
                .name("bitchord-mpris".to_string())
                .spawn(move || {
                    let Ok(rt) = tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build()
                    else {
                        return;
                    };
                    let local = tokio::task::LocalSet::new();
                    local.block_on(&rt, async move {
                        let Ok(player) = mpris_server::Player::builder("com.music.bitchord.linux")
                            .identity("BitChord")
                            .desktop_entry("BitChord")
                            .can_play(true)
                            .can_pause(true)
                            .can_go_next(true)
                            .can_go_previous(true)
                            .can_control(true)
                            .build()
                            .await
                        else {
                            return;
                        };

                        let app_play = app.clone();
                        let flag_play = Arc::clone(&playing_for_thread);
                        player.connect_play(move |_| {
                            if !flag_play.load(Ordering::Relaxed) {
                                let _ = app_play.emit("bitchord-playback:thumbar-action", "togglePlay");
                            }
                        });

                        let app_pause = app.clone();
                        let flag_pause = Arc::clone(&playing_for_thread);
                        player.connect_pause(move |_| {
                            if flag_pause.load(Ordering::Relaxed) {
                                let _ = app_pause.emit("bitchord-playback:thumbar-action", "togglePlay");
                            }
                        });

                        let app_pp = app.clone();
                        player.connect_play_pause(move |_| {
                            let _ = app_pp.emit("bitchord-playback:thumbar-action", "togglePlay");
                        });

                        let app_next = app.clone();
                        player.connect_next(move |_| {
                            let _ = app_next.emit("bitchord-playback:thumbar-action", "next");
                        });

                        let app_prev = app.clone();
                        player.connect_previous(move |_| {
                            let _ = app_prev.emit("bitchord-playback:thumbar-action", "previous");
                        });

                        let task = player.run();
                        tokio::pin!(task);

                        loop {
                            tokio::select! {
                                _ = &mut task => break,
                                msg = mpris_rx.recv() => {
                                    let Some(upd) = msg else { break };
                                    let mut meta_builder = mpris_server::Metadata::builder()
                                        .title(upd.title);
                                    if !upd.artist.trim().is_empty() {
                                        meta_builder = meta_builder.artist([upd.artist]);
                                    }
                                    if let Some(alb) = upd.album.filter(|s| !s.trim().is_empty()) {
                                        meta_builder = meta_builder.album(alb);
                                    }
                                    if let Some(art) = upd.artwork_url.filter(|s| !s.trim().is_empty()) {
                                        meta_builder = meta_builder.art_url(art);
                                    }
                                    let status = if upd.playing {
                                        mpris_server::PlaybackStatus::Playing
                                    } else {
                                        mpris_server::PlaybackStatus::Paused
                                    };
                                    let _ = player.set_playback_status(status).await;
                                    let _ = player.set_metadata(meta_builder.build()).await;
                                }
                            }
                        }
                    });
                })
                .ok();

            Self {
                mpris_tx,
                playing_flag,
            }
        }
        #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
        {
            let _ = app;
            Self { _phantom: () }
        }
    }

    pub fn update(
        &self,
        title: &str,
        artist: &str,
        album: Option<&str>,
        artwork_url: Option<&str>,
        playing: bool,
    ) {
        #[cfg(windows)]
        {
            let guard = self.controls.lock();
            if let Some((_, ref smtc)) = *guard {
                let status = if playing {
                    MediaPlaybackStatus::Playing
                } else {
                    MediaPlaybackStatus::Paused
                };
                let _ = smtc.SetPlaybackStatus(status);
                if let Ok(updater) = smtc.DisplayUpdater() {
                    let _ = updater.SetType(MediaPlaybackType::Music);
                    if let Ok(props) = updater.MusicProperties() {
                        let _ = props.SetTitle(&HSTRING::from(title));
                        let _ = props.SetArtist(&HSTRING::from(artist));
                        if let Some(alb) = album {
                            let _ = props.SetAlbumTitle(&HSTRING::from(alb));
                        }
                    }
                    if let Some(art) = artwork_url {
                        if let Ok(uri) = windows::Foundation::Uri::CreateUri(&HSTRING::from(art)) {
                            if let Ok(stream_ref) = RandomAccessStreamReference::CreateFromUri(&uri) {
                                let _ = updater.SetThumbnail(&stream_ref);
                            }
                        }
                    }
                    let _ = updater.Update();
                }
            }
        }
        #[cfg(target_os = "macos")]
        {
            let mut guard = self.controls.lock();
            if let Some(ref mut mc) = *guard {
                let _ = mc.set_metadata(MediaMetadata {
                    title: Some(title),
                    artist: if artist.is_empty() { None } else { Some(artist) },
                    album: album.filter(|s| !s.is_empty()),
                    cover_url: artwork_url.filter(|s| !s.is_empty()),
                    duration: None,
                });
                let _ = mc.set_playback(if playing {
                    MediaPlayback::Playing { progress: None }
                } else {
                    MediaPlayback::Paused { progress: None }
                });
            }
        }
        #[cfg(target_os = "linux")]
        {
            self.playing_flag.store(playing, Ordering::Relaxed);
            let _ = self.mpris_tx.send(MprisUpdate {
                title: title.to_string(),
                artist: artist.to_string(),
                album: album.map(|s| s.to_string()),
                artwork_url: artwork_url.map(|s| s.to_string()),
                playing,
            });
        }
        #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
        {
            let _ = (title, artist, album, artwork_url, playing);
        }
    }
}
