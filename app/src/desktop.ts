import '@/tauriBridge';
import { useMutation, useQuery } from '@tanstack/react-query';
import type { Track } from '@/data/music/types';
import type { QueueSource } from '@/playback/queue/timeline';
import { queryClient } from '@/lib/queryClient';

/**
 * The desktop app's own API (web/desktop/src/preload.ts), present only when
 * the site runs there. The bridge itself goes through window messages, as
 * with the extension; this is just the app's window behaviour.
 */
export interface DesktopSettings {
  /** Closing the window keeps BitChord running in the system tray (the menu bar on macOS). */
  closeToTray: boolean;
  /** Route addon streams directly to Windows WASAPI Exclusive mode instead of Shared mode. */
  bitPerfect?: boolean;
  /** Optional Windows WASAPI playback device id (null/undefined = system default). */
  outputDeviceId?: string | null;
}

export interface SavedPlayback {
  accountId: string | null;
  track: Track;
  positionSec: number;
  durationSec: number;
  source: QueueSource | null;
  savedAt: number;
}

interface WindowControls {
  minimize(): void;
  maximize(): void;
  close(): void;
}

interface DesktopWindow {
  state(): Promise<{ maximized: boolean; fullscreen: boolean }>;
  setFullScreen(on: boolean): Promise<boolean>;
  onStateChange?(callback: (state: { maximized: boolean; fullscreen: boolean }) => void): () => void;
}

export type ThumbarAction = 'toggleShuffle' | 'previous' | 'togglePlay' | 'play' | 'pause' | 'next' | 'cycleRepeat';

export interface ThumbarState {
  hasTrack: boolean;
  playing: boolean;
  hasNext: boolean;
  shuffle: boolean;
  repeat: 'off' | 'all' | 'one';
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

export interface DesktopApi {
  platform: string;
  runtime?: string;
  settings: {
    get(): Promise<DesktopSettings>;
    set(change: Partial<DesktopSettings>): Promise<DesktopSettings>;
  };
  yt?: {
    openSignIn(addAccount?: boolean, loginHint?: string | null): Promise<void>;
    signOut(): Promise<void>;
  };
  smtc?: {
    update(payload: {
      title: string;
      artist: string;
      album?: string | null;
      artworkUrl?: string | null;
      playing: boolean;
    }): Promise<void>;
  };
  audio?: {
    listDevices(): Promise<AudioDeviceInfo[]>;
    getState(): Promise<AudioPlaybackState>;
    load(params: {
      url: string;
      transport?: string | null;
      codecHint?: string | null;
      kbpsHint?: number | null;
      startSec?: number;
      autoplay?: boolean;
      referenceUrl?: string | null;
      videoId?: string | null;
    }): Promise<AudioPlaybackState>;
    measureAlignment?(params: {
      url: string;
      transport?: string | null;
      codecHint?: string | null;
      referenceUrl: string;
      videoId?: string | null;
    }): Promise<number | null>;
    setPaused(paused: boolean): Promise<AudioPlaybackState>;
    seek(seconds: number): Promise<AudioPlaybackState>;
    setVolume(volume: number): Promise<void>;
    setMuted(muted: boolean): Promise<void>;
    stop(): Promise<void>;
    onStateChange(callback: (state: AudioPlaybackState) => void): () => void;
  };
  openExternal?(url: string): Promise<void>;
  replay?: {
    recordSample(sample: {
      videoId: string;
      title: string;
      artist: string;
      albumName?: string | null;
      albumId?: string | null;
      artistId?: string | null;
      thumbnailUrl?: string | null;
      durationMs?: number;
    }): Promise<void>;
    stopRecorder(): Promise<void>;
    summary(period: string): Promise<{
      period: string;
      label: string;
      totalMs: number;
      totalPlays: number;
      minutes: number;
      hours: number;
      songs: Array<{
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
      }>;
      artists: Array<{
        title: string;
        subtitle?: string | null;
        artworkUrl?: string | null;
        browseId?: string | null;
        ms: number;
        plays: number;
      }>;
      albums: Array<{
        title: string;
        subtitle?: string | null;
        artworkUrl?: string | null;
        browseId?: string | null;
        ms: number;
        plays: number;
      }>;
      hourOfDay: number[];
      peakHour?: number | null;
      busiestDay?: string | null;
      busiestDayMs: number;
      distinctSongs: number;
      distinctArtists: number;
      distinctAlbums: number;
      since?: string | null;
      peers: Array<{
        deviceId: string;
        name: string;
        updatedAt: number;
        months: Record<string, string>;
      }>;
    }>;
    exportBackup(): Promise<string>;
    importBackup(jsonText: string): Promise<{ months: number; settings: number; from: string; at: string }>;
    detectSyncFolders?(): Promise<string[]>;
    syncFolder?(folderPath: string): Promise<{
      exportedMonths: number;
      importedMonths: number;
      backupFiles: number;
      syncPath: string;
    }>;
    mergePcIntoPhone?(params: { jsonText: string; fullHistory?: boolean; saveToFolder?: string }): Promise<{
      jsonText: string;
      fileName: string;
      savedPath?: string | null;
      mergedMonths: number;
      addedMinutes: number;
      state: unknown;
    }>;
    syncPhoneInFolder?(params: { folderPath: string; fullHistory?: boolean }): Promise<{
      jsonText: string;
      fileName: string;
      savedPath?: string | null;
      mergedMonths: number;
      addedMinutes: number;
      state: unknown;
    }>;
  };
  drive?: {
    state(): Promise<{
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
      peers: Array<{
        deviceId: string;
        name: string;
        updatedAt: number;
        months: Record<string, string>;
      }>;
    }>;
    setOptions(options: {
      frequency?: string;
      deviceName?: string;
      customClientId?: string;
      customClientSecret?: string;
      scopeMode?: string;
      syncFolder?: string;
      includePeerStats?: boolean;
    }): Promise<unknown>;
    connect(): Promise<unknown>;
    disconnect(): Promise<unknown>;
    syncNow(push?: boolean): Promise<unknown>;
    devices(): Promise<
      Array<{
        deviceId: string;
        name: string;
        updatedAt: number;
        months: number;
        sizeBytes: number;
      }>
    >;
    onStateChange(callback: (state: unknown) => void): () => void;
    onProgress(callback: (progress: { step: string; device?: string; done?: number; total?: number }) => void): () => void;
  };
  paths?: {
    root(): Promise<string>;
  };
  config?: {
    get(): Promise<Record<string, unknown>>;
    set(patch: Record<string, unknown>): Promise<Record<string, unknown>>;
  };
  playback?: {
    get(): Promise<SavedPlayback | null>;
    set(state: SavedPlayback): Promise<SavedPlayback | null>;
    saveNow(state: SavedPlayback): void;
    updateThumbar?(state: ThumbarState): void;
    onThumbarAction?(callback: (action: ThumbarAction) => void): () => void;
  };
  windowControls?: WindowControls;
  window?: DesktopWindow;
}

export const desktop: DesktopApi | null =
  typeof window !== 'undefined' ? ((window as { bitchordDesktop?: DesktopApi }).bitchordDesktop ?? null) : null;

const settingsKey = ['desktop', 'settings'] as const;

export function useDesktopSettings() {
  return useQuery({ queryKey: settingsKey, queryFn: () => desktop!.settings.get(), enabled: !!desktop, staleTime: Infinity });
}

export function useSetDesktopSettings() {
  return useMutation({
    mutationFn: (change: Partial<DesktopSettings>) => desktop!.settings.set(change),
    onMutate: (change) => {
      const before = queryClient.getQueryData<DesktopSettings>(settingsKey);
      if (before) queryClient.setQueryData(settingsKey, { ...before, ...change });
      return before;
    },
    onSuccess: (settings) => queryClient.setQueryData(settingsKey, settings),
    onError: (_error, _change, before) => before && queryClient.setQueryData(settingsKey, before),
  });
}
