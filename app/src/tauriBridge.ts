import { invoke } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import { getCurrentWindow } from '@tauri-apps/api/window';

const BRIDGE_CHANNEL = 'bitchord-bridge';
const BRIDGE_PROTOCOL = 1;

interface BridgeRequestMessage {
  channel?: string;
  protocol?: number;
  direction?: string;
  id?: string;
  method?: string;
  params?: Record<string, unknown>;
}

interface BridgeEventPayload {
  event: string;
  data?: unknown;
}

export interface AudioDeviceInfo {
  id: string;
  name: string;
  isDefault: boolean;
}

export interface AudioTelemetry {
  codec?: string | null;
  sampleRateHz?: number | null;
  bitDepth?: number | null;
  bitrateKbps?: number | null;
  channels?: number | null;
  outputSampleRateHz?: number | null;
  outputBitDepth?: number | null;
  outputDevice?: string | null;
  wasapiMode: string;
  bitExact: boolean;
}

export interface AudioPlaybackState {
  active: boolean;
  status: 'idle' | 'loading' | 'playing' | 'paused' | 'ended' | 'error';
  positionSec: number;
  durationSec: number;
  volume: number;
  muted: boolean;
  telemetry: AudioTelemetry;
  error?: string | null;
  alignmentOffsetMs?: number | null;
}

export interface ReplaySample {
  videoId: string;
  title: string;
  artist: string;
  albumName?: string | null;
  albumId?: string | null;
  artistId?: string | null;
  thumbnailUrl?: string | null;
  durationMs?: number;
}

export interface ReplayTrackItem {
  song: {
    videoId: string;
    title: string;
    artist: string;
    thumbnailUrl?: string | null;
    artistId?: string | null;
    albumId?: string | null;
    albumName?: string | null;
  };
  ms: number;
  plays: number;
}

export interface ReplayNamedItem {
  title: string;
  subtitle?: string | null;
  artworkUrl?: string | null;
  browseId?: string | null;
  ms: number;
  plays: number;
}

export interface ReplayPeerItem {
  deviceId: string;
  name: string;
  updatedAt: number;
  months: Record<string, string>;
}

export interface ReplaySummary {
  period: string;
  label: string;
  totalMs: number;
  totalPlays: number;
  minutes: number;
  hours: number;
  songs: ReplayTrackItem[];
  artists: ReplayNamedItem[];
  albums: ReplayNamedItem[];
  hourOfDay: number[];
  peakHour?: number | null;
  busiestDay?: string | null;
  busiestDayMs: number;
  distinctSongs: number;
  distinctArtists: number;
  distinctAlbums: number;
  since?: string | null;
  peers: ReplayPeerItem[];
}

export interface DriveSyncState {
  config: {
    account?: string | null;
    accountName?: string | null;
    frequency: string;
    lastSyncAt: number;
    lastError?: string | null;
    needsSignIn: boolean;
    installId: string;
    deviceId?: string | null;
    deviceName: string;
    customClientId?: string | null;
    scopeMode?: string;
    linkedEmail?: string | null;
    linkedName?: string | null;
    syncFolder?: string | null;
    lastFolderSyncAt?: number;
    includePeerStats?: boolean;
    lastPhoneSyncAt?: number;
  };
  hasOAuthClient: boolean;
  peers: ReplayPeerItem[];
}

export interface DesktopSettings {
  closeToTray: boolean;
  bitPerfect: boolean;
  outputDeviceId?: string | null;
}

function isTauriRuntime(): boolean {
  if (typeof window === 'undefined') return false;
  const w = window as unknown as Record<string, unknown>;
  return Boolean(w.__TAURI_INTERNALS__ || w.__TAURI__);
}

function subscribeTauriEvent<T>(eventName: string, handler: (payload: T) => void): () => void {
  if (!isTauriRuntime()) return () => {};
  let disposed = false;
  let unlisten: UnlistenFn | undefined;
  void listen<T>(eventName, (ev) => {
    if (!disposed) handler(ev.payload);
  }).then((fn) => {
    if (disposed) fn();
    else unlisten = fn;
  });
  return () => {
    disposed = true;
    unlisten?.();
  };
}

function normalizeWindowState(raw: unknown): {
  maximized: boolean;
  fullscreen: boolean;
} {
  const s = (raw && typeof raw === 'object' ? raw : {}) as Record<string, unknown>;
  return {
    maximized: Boolean(s.maximized),
    fullscreen: Boolean(s.fullscreen ?? s.fullScreen),
  };
}

function detectDesktopPlatform(): string {
  if (typeof navigator === 'undefined') return 'linux';
  const ua = navigator.userAgent.toLowerCase();
  const navWithUad = navigator as Navigator & { userAgentData?: { platform?: string } };
  const plat = (navWithUad.userAgentData?.platform ?? navigator.platform ?? '').toLowerCase();
  if (plat.includes('win') || ua.includes('windows')) return 'win32';
  if (plat.includes('mac') || ua.includes('macintosh')) return 'darwin';
  if (plat.includes('linux') || ua.includes('linux') || ua.includes('x11')) return 'linux';
  return 'linux';
}

function installTauriBridge(): void {
  if (typeof window === 'undefined' || !isTauriRuntime()) return;

  const w = window as unknown as Record<string, unknown>;
  if (w.__bitchordTauriBridgeInstalled) return;
  w.__bitchordTauriBridgeInstalled = true;

  // Relay `@bitchord/shared/bridge` postMessage RPC envelopes to Tauri `bridge_call`
  window.addEventListener('message', (event: MessageEvent<BridgeRequestMessage>) => {
    if (event.source !== window) return;
    const msg = event.data;
    if (!msg || typeof msg !== 'object') return;
    if (msg.channel !== BRIDGE_CHANNEL || msg.protocol !== BRIDGE_PROTOCOL || msg.direction !== 'to-extension') return;
    if (typeof msg.id !== 'string' || typeof msg.method !== 'string') return;

    void invoke<Record<string, unknown>>('bridge_call', {
      request: {
        id: msg.id,
        method: msg.method,
        params: msg.params ?? {},
      },
    })
      .then((responseEnvelope) => {
        const targetOrigin = window.location.origin === 'null' ? '*' : window.location.origin;
        window.postMessage(responseEnvelope, targetOrigin);
      })
      .catch((err: unknown) => {
        const message = err instanceof Error ? err.message : String(err);
        const targetOrigin = window.location.origin === 'null' ? '*' : window.location.origin;
        window.postMessage(
          {
            channel: BRIDGE_CHANNEL,
            protocol: BRIDGE_PROTOCOL,
            direction: 'to-page',
            id: msg.id,
            ok: false,
            error: {
              code: 'internal',
              message,
            },
          },
          targetOrigin,
        );
      });
  });

  // Forward Rust-emitted bridge push events (e.g. yt.authState, spotify.authState)
  void listen<BridgeEventPayload>('bitchord-bridge:event', (ev) => {
    if (!ev.payload || typeof ev.payload.event !== 'string') return;
    const targetOrigin = window.location.origin === 'null' ? '*' : window.location.origin;
    window.postMessage(
      {
        channel: BRIDGE_CHANNEL,
        protocol: BRIDGE_PROTOCOL,
        direction: 'event',
        payload: {
          event: ev.payload.event,
          data: ev.payload.data,
        },
      },
      targetOrigin,
    );
  });

  // Forward tray / SMTC transport actions to any window listeners
  void listen<string>('bitchord-playback:thumbar-action', (ev) => {
    if (typeof ev.payload === 'string') {
      window.dispatchEvent(
        new CustomEvent('bitchord:thumbar-action', { detail: ev.payload }),
      );
    }
  });

  const existing = (w.bitchordDesktop && typeof w.bitchordDesktop === 'object'
    ? w.bitchordDesktop
    : {}) as Record<string, unknown>;

  const windowControls = {
    minimize: () => {
      void invoke('window_control', { action: 'minimize' });
    },
    maximize: () => {
      void invoke('window_control', { action: 'maximize' });
    },
    toggleMaximize: () => {
      void invoke('window_control', { action: 'maximize' });
    },
    close: () => {
      void invoke('window_control', { action: 'close' });
    },
  };

  w.bitchordDesktop = {
    ...existing,
    isDesktop: true,
    platform: detectDesktopPlatform(),
    runtime: 'tauri',

    yt: {
      openSignIn: (addAccount = false, loginHint?: string | null) =>
        invoke<void>('yt_open_sign_in', { addAccount, loginHint: loginHint ?? null }),
      signOut: () => invoke<void>('yt_sign_out'),
    },

    settings: {
      get: () => invoke<DesktopSettings>('desktop_settings_get'),
      set: (change: Partial<DesktopSettings>) =>
        invoke<DesktopSettings>('desktop_settings_set', { change }),
    },

    config: {
      get: () => invoke<Record<string, unknown>>('desktop_config_get'),
      set: (patch: Record<string, unknown>) =>
        invoke<Record<string, unknown>>('desktop_config_set', { patch }),
    },

    playback: {
      get: () => invoke<unknown>('desktop_playback_get'),
      set: (playbackState: unknown) =>
        invoke<unknown>('desktop_playback_set', { playbackState }).then(() => playbackState),
      saveNow: (playbackState: unknown) => {
        void invoke<void>('desktop_playback_set', { playbackState });
      },
      updateThumbar: () => {},
      onThumbarAction: (cb: (action: string) => void) =>
        subscribeTauriEvent<string>('bitchord-playback:thumbar-action', cb),
    },

    paths: {
      root: () => invoke<string>('desktop_app_root'),
    },

    smtc: {
      update: (payload: {
        title: string;
        artist: string;
        album?: string | null;
        artworkUrl?: string | null;
        playing: boolean;
      }) =>
        invoke<void>('smtc_update', {
          title: payload.title,
          artist: payload.artist,
          album: payload.album ?? null,
          artworkUrl: payload.artworkUrl ?? null,
          playing: payload.playing,
        }),
    },

    audio: {
      listDevices: () => invoke<AudioDeviceInfo[]>('audio_list_devices'),
      getState: () => invoke<AudioPlaybackState>('audio_get_state'),
      load: (params: {
        url: string;
        transport?: string | null;
        codecHint?: string | null;
        kbpsHint?: number | null;
        startSec?: number;
        autoplay?: boolean;
        referenceUrl?: string | null;
        videoId?: string | null;
      }) =>
        invoke<AudioPlaybackState>('audio_load', {
          url: params.url,
          transport: params.transport ?? null,
          codecHint: params.codecHint ?? null,
          kbpsHint: params.kbpsHint ?? null,
          startSec: params.startSec ?? 0,
          autoplay: params.autoplay ?? true,
          referenceUrl: params.referenceUrl ?? null,
          videoId: params.videoId ?? null,
        }),
      measureAlignment: (params: {
        url: string;
        transport?: string | null;
        codecHint?: string | null;
        referenceUrl: string;
        videoId?: string | null;
      }) =>
        invoke<number | null>('audio_measure_alignment', {
          url: params.url,
          transport: params.transport ?? null,
          codecHint: params.codecHint ?? null,
          referenceUrl: params.referenceUrl,
          videoId: params.videoId ?? null,
        }),
      setPaused: (paused: boolean) => invoke<AudioPlaybackState>('audio_set_paused', { paused }),
      seek: (seconds: number) => invoke<AudioPlaybackState>('audio_seek', { seconds }),
      setVolume: (volume: number) => invoke<void>('audio_set_volume', { volume }),
      setMuted: (muted: boolean) => invoke<void>('audio_set_muted', { muted }),
      stop: () => invoke<void>('audio_stop'),
      onStateChange: (cb: (state: AudioPlaybackState) => void) =>
        subscribeTauriEvent<AudioPlaybackState>('audio:state', cb),
    },

    openExternal: (url: string) => invoke<void>('open_external_url', { url }),

    replay: {
      recordSample: (sample: ReplaySample) =>
        invoke<void>('replay_record_sample', { sample }),
      stopRecorder: () => invoke<void>('replay_stop_recorder'),
      summary: (period: string) =>
        invoke<ReplaySummary>('replay_summary', { period }),
      exportBackup: () => invoke<string>('replay_export_backup'),
      importBackup: (jsonText: string) =>
        invoke<{ months: number; settings: number; from: string; at: string }>('replay_import_backup', {
          jsonText,
        }),
      detectSyncFolders: () => invoke<string[]>('replay_detect_sync_folders'),
      syncFolder: (folderPath: string) =>
        invoke<{ exportedMonths: number; importedMonths: number; backupFiles: number; syncPath: string }>(
          'replay_sync_folder',
          { folderPath },
        ),
      mergePcIntoPhone: (params: { jsonText: string; fullHistory?: boolean; saveToFolder?: string }) =>
        invoke<{
          jsonText: string;
          fileName: string;
          savedPath?: string | null;
          mergedMonths: number;
          addedMinutes: number;
          state: DriveSyncState;
        }>('replay_merge_pc_into_phone', {
          jsonText: params.jsonText,
          fullHistory: params.fullHistory ?? false,
          saveToFolder: params.saveToFolder,
        }),
      syncPhoneInFolder: (params: { folderPath: string; fullHistory?: boolean }) =>
        invoke<{
          jsonText: string;
          fileName: string;
          savedPath?: string | null;
          mergedMonths: number;
          addedMinutes: number;
          state: DriveSyncState;
        }>('replay_sync_phone_in_folder', {
          folderPath: params.folderPath,
          fullHistory: params.fullHistory ?? false,
        }),
    },

    drive: {
      state: () => invoke<DriveSyncState>('drive_state'),
      setOptions: (options: {
        frequency?: string;
        deviceName?: string;
        customClientId?: string;
        customClientSecret?: string;
        scopeMode?: string;
        syncFolder?: string;
        includePeerStats?: boolean;
      }) => invoke<DriveSyncState>('drive_set_options', options),
      connect: () => invoke<{ state: DriveSyncState }>('drive_connect'),
      disconnect: () => invoke<DriveSyncState>('drive_disconnect'),
      syncNow: (push = true) => invoke<{ uploaded: number; downloaded: number; state: DriveSyncState }>('drive_sync_now', { push }),
      devices: () =>
        invoke<
          Array<{
            deviceId: string;
            name: string;
            updatedAt: number;
            months: number;
            sizeBytes: number;
          }>
        >('drive_devices'),
      onStateChange: (cb: (state: DriveSyncState) => void) =>
        subscribeTauriEvent<DriveSyncState>('drive:state', cb),
      onProgress: (cb: (progress: { step: string; device?: string; done?: number; total?: number }) => void) =>
        subscribeTauriEvent('drive:progress', cb),
    },

    windowControls,
    window: {
      state: async () => {
        const win = getCurrentWindow();
        const [maximized, fullscreen] = await Promise.all([
          win.isMaximized().catch(() => false),
          win.isFullscreen().catch(() => false),
        ]);
        return { maximized, fullscreen };
      },
      setFullScreen: async (on: boolean) => {
        await invoke('window_control', { action: on ? 'fullscreen-on' : 'fullscreen-off' });
        return on;
      },
      onStateChange: (cb: (state: { maximized: boolean; fullscreen: boolean }) => void) =>
        subscribeTauriEvent('bitchord-desktop:window-state', (raw) => cb(normalizeWindowState(raw))),
      startDragging: () => getCurrentWindow().startDragging().catch(() => {}),
    },
  };
}

installTauriBridge();

export {};
