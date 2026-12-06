import type { DetectedExtension } from '@bitchord/shared/bridge';
import { create } from 'zustand';
import { desktop, type AudioPlaybackState } from '@/desktop';
import type { Track } from '@/data/music/types';
import { extensionQueryKey } from '@/extension/useExtension';
import { artworkAtPixels } from '@/lib/artwork';
import { queryClient } from '@/lib/queryClient';
import { extendStation } from '@/playback/queue/builder';
import {
  applyJump,
  asEntry,
  BACK_RESTARTS_AFTER_SEC,
  buildContextQueue,
  buildOneOffQueue,
  playedUserQueueIndices,
  sectionedOrder,
  shuffledStartingOrder,
  shuffledUpcomingOrder,
  upcomingUserQueueIndices,
  userQueueInsertionIndex,
  type QueueEntry,
  type QueueSource,
} from '@/playback/queue/timeline';
import { summary } from '@/addons/format';
import type { ResolvedAddonStream } from '@/addons/resolve';
import { equalPowerCrossfade } from '@/playback/equalPowerFade';
import { trackLog } from '@/playback/trackLog';
import type { LoadedTrack, SourceMergeResult, StreamStats, TrackMeta, YouTubeEngine } from '@/playback/youtube/engine';

export interface NowPlaying {
  videoId: string;
  /** Original videoIds before Prefer Music Only / Convert to Audio/Video swapped the entry's cut. */
  aliasVideoIds?: string[];
  title: string;
  artist: string;
  /** Largest available; size it for display with sizedArtwork(). */
  artworkUrl: string | null;
  durationSec: number;
  /** "251 opus 140kbps via VISIONOS", once known; for the debug panel. */
  streamInfo: string | null;
  /** The audio stream field by field, once known; for stats for nerds. */
  stream: (StreamStats & { client: string }) | null;
  /** Human format summary returned by the engine (e.g. "FLAC 24-bit / 96kHz"). */
  format?: string | null;
  /** Source loudness metadata from YouTube player_config, in dB. */
  loudnessDb?: number | null;
}

export interface AudioPipelineRuntime {
  webAudioActive: boolean;
  audioContextState: AudioContextState | null;
  outputSampleRateHz: number | null;
  baseLatencyMs: number | null;
  outputLatencyMs: number | null;
  sinkId: string | null;
  bufferedAheadSec: number | null;
  playbackRate: number | null;
  deckGain: number;
  nativeEngine?: boolean;
  wasapiMode?: string | null;
  outputDevice?: string | null;
  outputBitDepth?: number | null;
  bitExact?: boolean;
}

export type PlayerStatus = 'idle' | 'loading' | 'playing' | 'paused' | 'buffering' | 'error';
export type RepeatMode = 'off' | 'all' | 'one';

/** Crossfade lengths offered, in seconds; 0 is off. */
export const CROSSFADE_CHOICES = [0, 3, 6, 9, 12] as const;

interface Settings {
  shuffle: boolean;
  repeat: RepeatMode;
  /** Keep playing similar music (YouTube Music radio) when the queue runs out. */
  autoplay: boolean;
  volume: number;
  muted: boolean;
  crossfadeSec: number;
  /** Stats for nerds: the stream's codec, bitrate and sample rate under the artist. */
  showNerdStats: boolean;
  /** Play a music video as its catalogue song (the phone's "Prefer music-only version"). */
  preferMusicOnly: boolean;
}

interface PlayerState extends Settings {
  /** The whole timeline: what played, what plays, what's next (playback/queue/timeline.ts). */
  queue: QueueEntry[];
  /** The playing entry in [queue]; -1 when nothing is loaded. */
  index: number;
  nowPlaying: NowPlaying | null;
  status: PlayerStatus;
  error: string | null;
  /** Bumped whenever the audio element in front changes (crossfade swaps them). */
  deck: number;
  /** Monotonic counters bumped by previous()/next() so UI skip icons animate on keyboard/thumbar skips too. */
  prevPulse: number;
  nextPulse: number;

  /** Plays [tracks] as the context (an album, a playlist), from [startIndex]. */
  playTracks: (tracks: Track[], startIndex: number, source: QueueSource) => void;
  /** Plays one song on its own (search, home); AutoPlay carries on after it. */
  playTrack: (track: Track, source: QueueSource) => void;
  /** Plays a bare video id (the Debug page). */
  playVideo: (videoId: string, hint?: Partial<Omit<NowPlaying, 'videoId'>>) => Promise<void>;
  playNext: (tracks: Track[], source?: QueueSource | null) => void;
  addToQueue: (tracks: Track[], source?: QueueSource | null) => void;
  /** Tapping a row in Up Next (QueueTimeline.computeJumpOrder). */
  jumpTo: (index: number) => void;
  removeAt: (index: number) => void;
  /** Moves an upcoming row; both indices are into [queue] and after the playing one. */
  move: (from: number, to: number) => void;
  /** "Clear": the upcoming hand-queued tracks. The album or playlist and AutoPlay stay. */
  clearUpNext: () => void;
  next: () => void;
  previous: () => void;
  togglePlay: () => void;
  seek: (seconds: number) => void;
  toggleShuffle: () => void;
  cycleRepeat: () => void;
  setAutoplay: (on: boolean) => void;
  setVolume: (volume: number) => void;
  toggleMute: () => void;
  setCrossfade: (seconds: number) => void;
  setShowNerdStats: (on: boolean) => void;
  setPreferMusicOnly: (on: boolean) => void;
}

// ---- Settings, kept across visits ---------------------------------------------------

const SETTINGS_KEY = 'bitchord:player';
const DEFAULT_SETTINGS: Settings = {
  shuffle: false,
  repeat: 'off',
  autoplay: true,
  volume: 1,
  muted: false,
  crossfadeSec: 0,
  showNerdStats: false,
  preferMusicOnly: false,
};

function loadSettings(): Settings {
  try {
    return { ...DEFAULT_SETTINGS, ...(JSON.parse(localStorage.getItem(SETTINGS_KEY) ?? '{}') as Partial<Settings>) };
  } catch {
    return DEFAULT_SETTINGS;
  }
}

function saveSettings(state: Settings) {
  const { shuffle, repeat, autoplay, volume, muted, crossfadeSec, showNerdStats, preferMusicOnly } = state;
  localStorage.setItem(
    SETTINGS_KEY,
    JSON.stringify({ shuffle, repeat, autoplay, volume, muted, crossfadeSec, showNerdStats, preferMusicOnly }),
  );
}

// ---- Decks: two engines, so a crossfade can play the next track under this one ------------

interface Deck {
  engine: YouTubeEngine;
  audio: HTMLAudioElement;
  /** The crossfade's share of the volume, 0–1. */
  gain: number;
}

let decks: Deck[] | null = null;
let decksPromise: Promise<Deck[]> | null = null;
let active = 0;
let latestNativeAudio: AudioPlaybackState | null = null;
let latestNativeAudioAtMs = 0;
let playheadJumpSeq = 0;
const alignmentOffsets = new Map<string, number>();
let nativeSubBound = false;
let desktopTelemetryBound = false;
/**
 * Position in seconds for a track restored on startup before the audio deck is
 * loaded. Cleared once `startAt` or `prefetchRestoredTrack` finishes loading.
 */
let restoredPositionSec: number | null = null;
/** Background prefetch state for a restored/synced track before the user clicks Play. */
let prefetching: { token: number; videoId: string; startPlay: boolean; seekToSec: number | null } | null = null;
let prefetchedVideoId: string | null = null;
let applyingPrefetch = false;

export function isApplyingPrefetch(): boolean {
  return applyingPrefetch;
}

/** The audio element in front, if playback has started at least once. */
export function getAudio(): HTMLAudioElement | null {
  return decks?.[active]?.audio ?? null;
}

/**
 * "Upgrade quality" for the song in front: its addons asked again now (engine.upgradeNow).
 * Null when it isn't on YouTube's own copy, or a look is already running.
 */
export function upgradeQuality(): Promise<boolean | null> {
  return decks?.[active]?.engine.upgradeNow() ?? Promise.resolve(null);
}

/** "Revert to original": the song in front, from an addon back to YouTube's own upload. */
export function revertToOriginal(): boolean {
  return decks?.[active]?.engine.revertToOriginal() ?? false;
}

function activeIsNative(): boolean {
  return Boolean(decks?.[active]?.engine.isNativeAddon);
}

/**
 * Where the song in front is, in seconds, and whether it's moving. Its
 * element, except while a loop mix plays it from a deck: then the mix's own
 * beat clock, which loops and follows the tempo ramp (the element is paused
 * underneath). The lyrics and the seek bars read this.
 */
export function getPlayhead(): { sec: number; paused: boolean; sampledAtMs?: number; jumpSeq?: number } | null {
  const audio = getAudio();
  const { nowPlaying } = usePlayer.getState();
  if (activeIsNative() && latestNativeAudio && (!prefetching || prefetching.startPlay)) {
    return {
      sec: latestNativeAudio.positionSec,
      paused: latestNativeAudio.status !== 'playing',
      sampledAtMs: latestNativeAudioAtMs,
      jumpSeq: playheadJumpSeq,
    };
  }
  if (audio && (!prefetching || prefetching.startPlay)) {
    return { sec: audio.currentTime, paused: audio.paused, sampledAtMs: performance.now(), jumpSeq: playheadJumpSeq };
  }
  if (nowPlaying && restoredPositionSec !== null) {
    return { sec: restoredPositionSec, paused: true, sampledAtMs: performance.now(), jumpSeq: playheadJumpSeq };
  }
  return null;
}

/** Live runtime snapshot of the active HTMLAudioElement / native WASAPI graph for the Audio Pipeline dialog. */
export function getAudioPipelineRuntime(): AudioPipelineRuntime {
  const deck = decks?.[active] ?? null;
  const audio = deck?.audio ?? null;

  if (deck?.engine.isNativeAddon && latestNativeAudio) {
    const t = latestNativeAudio.telemetry;
    return {
      webAudioActive: false,
      audioContextState: null,
      outputSampleRateHz: t.outputSampleRateHz ?? t.sampleRateHz ?? null,
      baseLatencyMs: null,
      outputLatencyMs: null,
      sinkId: null,
      bufferedAheadSec:
        latestNativeAudio.durationSec > latestNativeAudio.positionSec
          ? Math.round((latestNativeAudio.durationSec - latestNativeAudio.positionSec) * 10) / 10
          : 0,
      playbackRate: 1,
      deckGain: deck.gain,
      nativeEngine: true,
      wasapiMode: t.wasapiMode,
      outputDevice: t.outputDevice ?? null,
      outputBitDepth: t.outputBitDepth ?? t.bitDepth ?? null,
      bitExact: t.bitExact,
    };
  }

  let bufferedAheadSec: number | null = null;
  if (audio && audio.buffered.length > 0) {
    const t = audio.currentTime;
    for (let i = 0; i < audio.buffered.length; i++) {
      const start = audio.buffered.start(i);
      const end = audio.buffered.end(i);
      if (t >= start - 0.1 && t <= end) {
        bufferedAheadSec = Math.max(0, end - t);
        break;
      }
    }
  }

  const sinkFromAudio = audio && 'sinkId' in audio && typeof (audio as HTMLAudioElement & { sinkId?: unknown }).sinkId === 'string'
    ? ((audio as HTMLAudioElement & { sinkId: string }).sinkId || 'default')
    : null;

  return {
    webAudioActive: false,
    audioContextState: null,
    outputSampleRateHz: null,
    baseLatencyMs: null,
    outputLatencyMs: null,
    sinkId: sinkFromAudio,
    bufferedAheadSec: bufferedAheadSec !== null ? Math.round(bufferedAheadSec * 10) / 10 : null,
    playbackRate: audio && Number.isFinite(audio.playbackRate) ? audio.playbackRate : null,
    deckGain: deck?.gain ?? 1,
  };
}

function getDecks(): Promise<Deck[]> {
  decksPromise ??= (async () => {
    // Shaka, YouTube.js and googlevideo are the heavy part of the app; they
    // load on the first play, not with the page (prompt §3).
    const { YouTubeEngine } = await import('@/playback/youtube/engine');
    decks = [0, 1].map((n) => {
      const audio = new Audio();
      audio.preload = 'auto';
      // Media from another origin is silent inside an AudioContext unless it
      // is fetched with CORS (prompt §6, the Web Audio caveat).
      audio.crossOrigin = 'anonymous';
      const engine = new YouTubeEngine(audio);
      const deck: Deck = { engine, audio, gain: 1 };
      engine.onFatal = (videoId, message) => {
        if (decks?.[active] !== deck) return;
        trackLog.e(`stopped: ${message}`, videoId);
        usePlayer.setState({ status: 'error', error: message });
      };
      engine.onRecovered = (track) => {
        if (decks?.[active] !== deck) return;
        // Keep YouTube Music's title and artist: without the queue's track the
        // video's own ("Doja Cat - Woman" by "dojacatVEVO") would replace them.
        const { queue, index } = usePlayer.getState();
        const entry = queue[index];
        applyTrack(track, entry?.track.videoId === track.videoId ? entry.track : undefined);
      };
      engine.onMergeSource = (videoId, meta, stream) => swapSourceUpgrade(deck, videoId, meta, stream);
      engine.onRevertSource = (videoId, meta, stream) => swapSourceRevert(deck, videoId, meta, stream);
      bindElement(deck, n);
      return deck;
    });
    if (desktop?.audio && !nativeSubBound) {
      nativeSubBound = true;
      desktop.audio.onStateChange((st) => {
        latestNativeAudio = st;
        latestNativeAudioAtMs = performance.now();
        if (!activeIsNative()) return;
        if (prefetching && !prefetching.startPlay) return;
        if (st.status === 'playing') {
          usePlayer.setState({ status: 'playing' });
          if ('mediaSession' in navigator) navigator.mediaSession.playbackState = 'playing';
          maybeCrossfade();
          ensureAutoplay();
        } else if (st.status === 'paused') {
          usePlayer.setState({ status: 'paused' });
          if ('mediaSession' in navigator) navigator.mediaSession.playbackState = 'paused';
        } else if (st.status === 'loading') {
          usePlayer.setState({ status: 'buffering' });
        } else if (st.status === 'ended') {
          endedListeners.forEach((listener) => listener());
          if (fade?.pending) cancelCrossfade();
          void advance(true).then(intent);
        } else if (st.status === 'error') {
          usePlayer.setState({
            status: 'error',
            error:
              st.error ||
              (desktop?.platform === 'darwin'
                ? 'Native CoreAudio error'
                : desktop?.platform === 'linux'
                  ? 'Native ALSA audio error'
                  : 'Native WASAPI audio error'),
          });
        }
      });
    }
    bindDesktopTelemetry();
    applyVolumes();
    // For browser-driven tests: the elements aren't in the DOM.
    if (import.meta.env.DEV) Object.defineProperty(window, '__bcAudio', { get: getAudio, configurable: true });
    return decks;
  })();
  return decksPromise;
}

function applyVolumes() {
  const { volume, muted } = usePlayer.getState();
  const level = muted ? 0 : Math.min(1, Math.max(0, volume));
  const nativeDeck = decks?.[active]?.engine.isNativeAddon
    ? decks[active]
    : (decks ?? []).find((d) => d.engine.isNativeAddon);
  if (nativeDeck && desktop?.audio) {
    void desktop.audio.setVolume(level * nativeDeck.gain);
    void desktop.audio.setMuted(muted);
  }
  for (const deck of decks ?? []) deck.audio.volume = level * deck.gain;
}

function extensionReady(): boolean {
  const detected = queryClient.getQueryData<DetectedExtension | null>(extensionQueryKey);
  return !!detected?.info.capabilities.includes('yt');
}

const artistNames = (track: Track) => track.artists.map((a) => a.name).join(', ');

/** What the engine needs to find a queued track on an addon. */
function metaOf(track: Track): TrackMeta {
  return {
    title: track.title,
    artist: artistNames(track),
    album: track.album?.name ?? null,
    durationSec: track.durationSec,
    artworkUrl: track.thumbnail,
  };
}

function hintOf(track: Track, aliasVideoIds?: string[]): NowPlaying {
  return {
    videoId: track.videoId,
    aliasVideoIds,
    title: track.title,
    artist: artistNames(track),
    artworkUrl: track.thumbnail,
    durationSec: track.durationSec ?? 0,
    streamInfo: null,
    stream: null,
    format: null,
    loudnessDb: null,
  };
}

// ---- Prefer Music Only --------------------------------------------------------------
//
// The phone's MusicOnlyPlayback: a music video plays as its catalogue song, and
// never starts as the video first. A row's watch-queue entry pairs the two cuts,
// so the song is one lookup away. The playing row and the next one are converted
// ahead of time, which lets crossfade and Automix plan against the song.

/** How long a row waits for its audio version before playing the video's own audio. */
const MUSIC_ONLY_TIMEOUT_MS = 15_000;

/** Videos already answered, so a crossfade waits for the answer instead of starting the video. */
const musicOnlyAnswered = new Set<string>();
const musicOnlyPending = new Map<string, Promise<void>>();

/** Off in a party, where everyone hears the one cut. */
function musicOnlyActive(): boolean {
  return usePlayer.getState().preferMusicOnly && !partyHooks?.inParty();
}

/** The catalogue cut of [videoId], through the same cached lookup the player menu uses. */
function musicOnlyCut(videoId: string): Promise<Track | null> {
  return Promise.race([
    queryClient.fetchQuery({
      queryKey: ['music', 'audio-version', videoId],
      queryFn: async () => (await import('@/data/music/api')).fetchAudioVersion(videoId),
      staleTime: Infinity,
      retry: 0,
    }),
    new Promise<null>((resolve) => setTimeout(() => resolve(null), MUSIC_ONLY_TIMEOUT_MS)),
  ]).catch(() => null);
}

/**
 * Replaces queue[at] with its catalogue cut when it is a music video. A lookup
 * that finds nothing settles the row: it plays the video's own audio, without
 * the picture. Coalesced per video id, so a crossfade waiting on the answer
 * does not ask again on every tick.
 */
function convertMusicOnly(at: number): Promise<void> {
  if (!musicOnlyActive()) {
    console.warn('[music-only] inactive (setting off or in party)');
    return Promise.resolve();
  }
  const entry = usePlayer.getState().queue[at];
  if (!entry) return Promise.resolve();
  if (musicOnlyAnswered.has(entry.track.videoId)) {
    console.warn('[music-only] already answered', entry.track.videoId);
    return Promise.resolve();
  }
  const videoId = entry.track.videoId;
  const running = musicOnlyPending.get(videoId);
  if (running) return running;
  const run = (async () => {
    try {
      const cut = await musicOnlyCut(videoId);
      if (!cut || cut.videoId === videoId) {
        musicOnlyAnswered.add(videoId);
        console.warn('[music-only] no audio version for', videoId);
        return;
      }
      if (!musicOnlyActive()) return;
      const current = usePlayer.getState();
      const now = current.queue[at];
      // The queue may have moved while the lookup ran; only replace the same row.
      if (!now || now.entryId !== entry.entryId || now.track.videoId !== videoId) return;
      const track: Track = {
        ...cut,
        index: now.track.index,
        plays: now.track.plays,
        thumbnail: cut.thumbnail ?? now.track.thumbnail,
      };
      const aliases = [...new Set([...(now.aliasVideoIds ?? []), videoId])];
      usePlayer.setState({ queue: current.queue.map((e, i) => (i === at ? { ...now, track, aliasVideoIds: aliases } : e)) });
      musicOnlyAnswered.add(videoId);
      musicOnlyAnswered.add(cut.videoId);
      console.warn('[music-only] converted', videoId, '->', cut.videoId, cut.title);
      trackLog.i(`music only: '${now.track.title}' plays as its catalogue song`, cut.videoId);
    } finally {
      musicOnlyPending.delete(videoId);
    }
  })();
  musicOnlyPending.set(videoId, run);
  return run;
}

/** Converts the row after the playing one, so a crossfade or blend can start the song, not the video. */
function convertNextMusicOnly(): void {
  if (!musicOnlyActive()) return;
  const { index } = usePlayer.getState();
  if (index >= 0) void convertMusicOnly(index + 1);
}

// ---- Listen Together's two doors (playback/PartySync.kt) ----------------------------
//
// Every user action reports an intent through [partyHooks]; that is how the
// party hears about it. What the party does to this player goes through
// [partyPlayer] instead, which reports nothing, so a correction can never
// come back around as a control.

export interface PartyHooks {
  /** The user did something to playback, or the queue moved on by itself. */
  onIntent(): void;
  /** True when a resume must wait for the party's scheduled start (partySync starts it). */
  shouldDeferPlay(): boolean;
  /** A listener in a host-locked party: play/pause is theirs alone. True when handled. */
  onLockedTransport(playing: boolean): boolean;
  /** In a party, AutoPlay is the party's: one elected member tops up the shared queue. */
  inParty(): boolean;
}

let partyHooks: PartyHooks | null = null;
export function setPartyHooks(hooks: PartyHooks | null): void {
  partyHooks = hooks;
}
const intent = () => partyHooks?.onIntent();
const inParty = () => !!partyHooks?.inParty();

// ---- Store ------------------------------------------------------------------------

/** Each load gets a number; an answer for an older one is dropped. */
let loadToken = 0;
/** Canonical positions of the queue before shuffle, for turning it off again. */
let canonical: Map<string, number> | null = null;

export const usePlayer = create<PlayerState>()((set, get) => ({
  ...loadSettings(),
  queue: [],
  index: -1,
  nowPlaying: null,
  status: 'idle',
  error: null,
  deck: 0,
  prevPulse: 0,
  nextPulse: 0,

  playTracks(tracks, startIndex, source) {
    if (!tracks.length) return;
    const { queue, index, shuffle } = get();
    const built = buildContextQueue(queue, index, tracks, startIndex, source);
    if (shuffle) {
      canonical = positions(built.timeline);
      set({ queue: shuffledStartingOrder(built.timeline, built.startIndex) });
      void startAt(0);
    } else {
      canonical = null;
      set({ queue: built.timeline });
      void startAt(built.startIndex);
    }
    intent();
  },

  playTrack(track, source) {
    const { queue, index } = get();
    canonical = null;
    set({ queue: buildOneOffQueue(queue, index, track, source) });
    void startAt(0);
    intent();
  },

  async playVideo(videoId, hint = {}) {
    get().playTrack(
      {
        videoId,
        title: hint.title ?? '',
        artists: hint.artist ? [{ name: hint.artist, id: null }] : [],
        album: null,
        durationSec: hint.durationSec ?? null,
        explicit: false,
        thumbnail: hint.artworkUrl ?? null,
        index: null,
        plays: null,
      },
      { title: 'Debug', type: 'other' },
    );
  },

  playNext(tracks, source = null) {
    insertUser(tracks, source, true);
    intent();
  },

  addToQueue(tracks, source = null) {
    insertUser(tracks, source, false);
    intent();
  },

  jumpTo(target) {
    const { queue, index } = get();
    if (target === index) return;
    const jumped = applyJump(queue, index, target);
    if (!jumped) return;
    set({ queue: jumped.timeline });
    void startAt(jumped.index);
    intent();
  },

  removeAt(at) {
    const { queue, index } = get();
    if (at === index || at < 0 || at >= queue.length) return;
    set({ queue: queue.filter((_, i) => i !== at), index: at < index ? index - 1 : index });
    void refillAutoplay();
    intent();
  },

  move(from, to) {
    const { queue, index } = get();
    if (from <= index || to <= index || from >= queue.length || to >= queue.length || from === to) return;
    const next = [...queue];
    const [entry] = next.splice(from, 1);
    next.splice(to, 0, entry!);
    set({ queue: next });
    intent();
  },

  clearUpNext() {
    const { queue, index } = get();
    const drop = new Set(upcomingUserQueueIndices(queue.map((e) => e.tier), index));
    set({ queue: queue.filter((_, i) => !drop.has(i)) });
    intent();
  },

  next() {
    set((s) => ({ nextPulse: s.nextPulse + 1 }));
    void advance(false).then(intent);
  },

  previous() {
    set((s) => ({ prevPulse: s.prevPulse + 1 }));
    const { index, queue, repeat } = get();
    const audio = getAudio();
    const posSec = activeIsNative() ? (latestNativeAudio?.positionSec ?? 0) : (audio?.currentTime ?? 0);
    if ((audio || activeIsNative()) && posSec > BACK_RESTARTS_AFTER_SEC) return get().seek(0);
    if (index > 0) void startAt(index - 1);
    else if (repeat === 'all' && queue.length > 1) void startAt(queue.length - 1);
    else return get().seek(0);
    intent();
  },

  togglePlay() {
    const audio = getAudio();
    const { nowPlaying, status, index } = get();
    if (!nowPlaying) return;
    if (prefetching && prefetching.videoId === nowPlaying.videoId) {
      prefetching.startPlay = !prefetching.startPlay;
      usePlayer.setState({ status: prefetching.startPlay ? 'loading' : 'paused' });
      intent();
      return;
    }
    if (activeIsNative() && desktop?.audio && status !== 'error') {
      const paused = latestNativeAudio ? latestNativeAudio.status !== 'playing' : status !== 'playing';
      if (partyHooks?.onLockedTransport(paused)) return;
      if (paused) {
        if (!partyHooks?.shouldDeferPlay()) void desktop.audio.setPaused(false);
      } else {
        cancelCrossfade();
        void desktop.audio.setPaused(true);
      }
      intent();
      return;
    }
    const resuming = !audio || audio.paused || status === 'error';
    // A listener in a party the host has locked: the press moves this device alone.
    if (partyHooks?.onLockedTransport(resuming)) return;
    if (!audio || status === 'error') {
      // A stopped, restored, or failed track starts again from where it was.
      void startAt(index, { startSec: audio?.currentTime ?? restoredPositionSec ?? 0 });
    } else if (audio.paused) {
      // In a party, a resume waits for the instant the server schedules for everyone.
      if (!partyHooks?.shouldDeferPlay()) void audio.play().catch((e: unknown) => trackLog.w(`play() refused: ${String(e)}`));
    } else {
      cancelCrossfade();
      audio.pause();
    }
    intent();
  },

  seek(seconds) {
    const audio = getAudio();
    const { nowPlaying } = get();
    if (activeIsNative() && desktop?.audio) {
      cancelCrossfade();
      const limit = latestNativeAudio?.durationSec || nowPlaying?.durationSec || seconds;
      const target = Math.max(0, Math.min(seconds, limit));
      if (latestNativeAudio) latestNativeAudio = { ...latestNativeAudio, positionSec: target };
      latestNativeAudioAtMs = performance.now();
      playheadJumpSeq++;
      void desktop.audio.seek(target).then((st) => {
        if (activeIsNative()) {
          latestNativeAudio = st;
          latestNativeAudioAtMs = performance.now();
        }
      });
      usePlayer.setState((s) => ({ deck: s.deck + 1 }));
      intent();
      return;
    }
    if (!audio || (prefetching && nowPlaying && prefetching.videoId === nowPlaying.videoId)) {
      if (!nowPlaying) return;
      const limit = nowPlaying.durationSec > 0 ? nowPlaying.durationSec : seconds;
      const clamped = Math.max(0, Math.min(seconds, limit));
      restoredPositionSec = clamped;
      if (prefetching) prefetching.seekToSec = clamped;
      usePlayer.setState((s) => ({ deck: s.deck + 1 }));
      return;
    }
    cancelCrossfade();
    audio.currentTime = Math.max(0, Math.min(seconds, audio.duration || seconds));
    updatePositionState();
    intent();
  },

  toggleShuffle() {
    const { queue, index, shuffle } = get();
    const head = queue.slice(0, index + 1);
    const upcoming = queue.slice(index + 1);
    if (!shuffle) {
      canonical = positions(queue);
      const order = shuffledUpcomingOrder(upcoming.map((e) => e.tier));
      set({ shuffle: true, queue: [...head, ...order.map((i) => upcoming[i]!)] });
    } else {
      // Back to the order the queue had, by section; tracks added since keep their place at the end.
      const known = canonical ?? new Map<string, number>();
      const restored = upcoming
        .map((entry, i) => ({ i, at: known.get(entry.entryId) ?? Number.MAX_SAFE_INTEGER - upcoming.length + i }))
        .sort((a, b) => a.at - b.at)
        .map((x) => x.i);
      const order = sectionedOrder(restored, upcoming.map((e) => e.tier));
      canonical = null;
      set({ shuffle: false, queue: [...head, ...order.map((i) => upcoming[i]!)] });
    }
    saveSettings(get());
  },

  cycleRepeat() {
    const repeat: RepeatMode = { off: 'all', all: 'one', one: 'off' }[get().repeat] as RepeatMode;
    set({ repeat });
    saveSettings(get());
    if (repeat === 'off') void refillAutoplay(true);
  },

  setAutoplay(autoplay) {
    set({ autoplay });
    saveSettings(get());
    if (autoplay) void refillAutoplay(true);
    else {
      // Turning it off takes the radio out of what's to come.
      const { queue, index } = get();
      set({ queue: queue.filter((e, i) => i <= index || e.tier !== 'autoplay') });
    }
  },

  setVolume(volume) {
    set({ volume: Math.min(1, Math.max(0, volume)), muted: false });
    applyVolumes();
    saveSettings(get());
  },

  toggleMute() {
    set({ muted: !get().muted });
    applyVolumes();
    saveSettings(get());
  },

  setCrossfade(crossfadeSec) {
    set({ crossfadeSec });
    saveSettings(get());
    if (crossfadeSec <= 0) cancelCrossfade();
  },


  setShowNerdStats(showNerdStats) {
    set({ showNerdStats });
    saveSettings(get());
  },

  setPreferMusicOnly(preferMusicOnly) {
    set({ preferMusicOnly });
    saveSettings(get());
    if (!preferMusicOnly) return;
    const { index, status } = get();
    if (index < 0) return;
    // A video already playing is swapped for its song, at the same position.
    const audio = getAudio();
    const swapping = (!!audio || activeIsNative()) && (status === 'playing' || status === 'paused' || status === 'buffering' || status === 'error');
    const startSec = getPlayhead()?.sec ?? audio?.currentTime ?? 0;
    const autoplay = status !== 'paused';
    const before = get().queue[index]?.track.videoId;
    void convertMusicOnly(index).then(() => {
      const state = get();
      if (!swapping || state.index !== index || state.queue[index]?.track.videoId === before) return;
      void startAt(index, { startSec, autoplay });
    });
    void convertMusicOnly(index + 1);
  },
}));

// For browser-driven tests, next to __bcAudio.
if (import.meta.env.DEV) {
  Object.assign(window, {
    __bcPlayer: usePlayer,
  });
}

function positions(queue: readonly QueueEntry[]): Map<string, number> {
  return new Map(queue.map((e, i) => [e.entryId, i]));
}

function insertUser(tracks: Track[], source: QueueSource | null, isNext: boolean) {
  if (!tracks.length) return;
  const { queue, index } = usePlayer.getState();
  const entries = tracks.map((t) => asEntry(t, 'user', source));
  if (index < 0) {
    usePlayer.setState({ queue: entries });
    void startAt(0);
    return;
  }
  const at = userQueueInsertionIndex(queue, index, isNext);
  usePlayer.setState({ queue: [...queue.slice(0, at), ...entries, ...queue.slice(at)] });
}

// ---- Loading and moving through the queue -------------------------------------------

/** Loads queue[at] into the deck in front and plays it. `auto` marks a move the player made on its own. */
async function startAt(at: number, { startSec = 0, auto = false, autoplay = true } = {}): Promise<void> {
  const state = usePlayer.getState();
  let entry = state.queue[at];
  if (!entry) return;
  prefetching = null;
  prefetchedVideoId = null;
  restoredPositionSec = null;
  cancelCrossfade();
  const token = ++loadToken;

  if (!extensionReady()) {
    usePlayer.setState({
      index: at,
      nowPlaying: { ...hintOf(entry.track), title: entry.track.title || 'Can’t play this here yet' },
      status: 'error',
      error: 'YouTube playback needs the BitChord extension.',
    });
    return;
  }

  usePlayer.setState({ index: at, nowPlaying: hintOf(entry.track, entry.aliasVideoIds), status: 'loading', error: null });
  updateMediaSession(usePlayer.getState().nowPlaying);
  try {
    // Prefer Music Only: the song, not the video, is what the deck loads.
    if (musicOnlyActive()) {
      await convertMusicOnly(at);
      if (token !== loadToken) return;
      const converted = usePlayer.getState().queue[at];
      if (!converted) return;
      if (converted.track.videoId !== entry.track.videoId) {
        entry = converted;
        usePlayer.setState({ nowPlaying: hintOf(entry.track, entry.aliasVideoIds) });
        updateMediaSession(usePlayer.getState().nowPlaying);
      }
    }
    const all = await getDecks();
    const deck = all[active]!;
    all[1 - active]!.engine.stop().catch(() => {});
    deck.gain = 1;
    applyVolumes();
    const track = await deck.engine.load(entry.track.videoId, {
      startSec,
      autoplay,
      meta: metaOf(entry.track),
      inParty: inParty(),
    });
    if (token !== loadToken) return;
    applyTrack(track, entry.track);
    if (!autoplay) usePlayer.setState({ status: 'paused' });
    afterTrackStarted();
    convertNextMusicOnly();
  } catch (error) {
    if (token !== loadToken || (error instanceof Error && error.name === 'SupersededError')) return;
    const message = error instanceof Error ? error.message : String(error);
    usePlayer.setState({ status: 'error', error: message });
    // A track the player reached on its own that can't play is skipped, as on the phone.
    if (auto && planNext(true)) {
      trackLog.w(`skipping: ${message}`, entry.track.videoId);
      setTimeout(() => {
        if (token === loadToken) void advance(true);
      }, 1500);
    }
  }
}

type NextPlan = { kind: 'repeat-one' } | { kind: 'index'; queue: QueueEntry[]; index: number };

/**
 * What comes after the playing track, without doing it. `auto` is a track
 * ending (repeat-one replays it); a Next tap moves on regardless.
 */
function planNext(auto: boolean): NextPlan | null {
  const { queue, index, repeat } = usePlayer.getState();
  if (auto && repeat === 'one') return { kind: 'repeat-one' };
  if (index + 1 < queue.length) return { kind: 'index', queue, index: index + 1 };
  if (repeat !== 'off' && queue.length) {
    // Round again: the hand-queued tracks have had their turn; the context repeats.
    const tiers = queue.map((e) => e.tier);
    const played = new Set(playedUserQueueIndices(tiers, index));
    const kept = queue.filter((e, i) => !played.has(i) && (e.tier !== 'user' || i > index));
    return kept.length ? { kind: 'index', queue: kept, index: 0 } : null;
  }
  return null;
}

async function advance(auto: boolean): Promise<void> {
  let plan = planNext(auto);
  if (!plan && usePlayer.getState().autoplay) {
    await refillAutoplay(true);
    plan = planNext(auto);
  }
  if (!plan) {
    // The end: leave the last track loaded and paused, as a music app does.
    if (auto) usePlayer.setState({ status: 'paused' });
    return;
  }
  if (plan.kind === 'repeat-one') {
    if (activeIsNative() && desktop?.audio) {
      if (latestNativeAudio) latestNativeAudio = { ...latestNativeAudio, positionSec: 0 };
      latestNativeAudioAtMs = performance.now();
      playheadJumpSeq++;
      void desktop.audio.seek(0);
      void desktop.audio.setPaused(false);
      return;
    }
    const audio = getAudio();
    if (audio) {
      audio.currentTime = 0;
      void audio.play();
    }
    return;
  }
  usePlayer.setState({ queue: plan.queue });
  await startAt(plan.index, { auto });
}

/** Once a track is under way: prune hand-queued tracks already played, and top up AutoPlay. */
function afterTrackStarted() {
  const { queue, index } = usePlayer.getState();
  const played = new Set(playedUserQueueIndices(queue.map((e) => e.tier), index));
  if (played.size) {
    usePlayer.setState({
      queue: queue.filter((_, i) => !played.has(i)),
      index: index - [...played].filter((i) => i < index).length,
    });
  }
  void refillAutoplay();
  warmNextAddonSearch();
}

/** Asks the addons about the next track ahead of time, so it starts without waiting on their search. */
function warmNextAddonSearch() {
  const { queue, index } = usePlayer.getState();
  const next = queue[index + 1]?.track;
  if (!next || !next.title) return;
  void import('@/addons/resolve').then(({ warmAddonSearch }) => warmAddonSearch(metaOf(next)));
}

// ---- AutoPlay ---------------------------------------------------------------------

/**
 * How many AutoPlay tracks wait after the playing one (Autoplay.MAX_QUEUED_AUTOPLAY).
 * Topped back up on every track change, as on the phone: a suggestion that
 * starts playing is replaced by a new one at the end, rather than the whole
 * station arriving in one burst once the queue has run dry.
 */
const MAX_QUEUED_AUTOPLAY = 10;
let refilling: Promise<void> | null = null;
/** The track the last top-up was seeded from, so one track isn't asked about twice. */
let autoplaySeed: string | null = null;
/** Seeds that gave nothing new, so the same empty radio isn't asked for again. */
const exhaustedSeeds = new Set<string>();

/**
 * [anySeed]: when the playing track's radio has nothing new left, seed from
 * the latest earlier track in the queue whose radio still might (the empty
 * queue watchdog, ensureAutoplay).
 */
function refillAutoplay(force = false, anySeed = false): Promise<void> {
  const { autoplay, repeat, queue, index } = usePlayer.getState();
  if (!autoplay || repeat !== 'off' || index < 0) return Promise.resolve();
  // A party's AutoPlay goes through the server (party/partySync.ts), never straight onto this queue.
  if (partyHooks?.inParty()) return Promise.resolve();
  const needed = MAX_QUEUED_AUTOPLAY - queue.slice(index + 1).filter((e) => e.tier === 'autoplay').length;
  if (needed <= 0) return Promise.resolve();
  // Seeded from the playing track (loadAutoplayForCurrentTrack), not the queue's tail.
  const playing = queue[index]?.track;
  // An addon's row (src:…) has no YouTube radio: the latest YouTube track before it seeds instead.
  const seedable = (id: string) => !exhaustedSeeds.has(id) && !id.startsWith('src:');
  let seed = playing;
  if (seed && !seedable(seed.videoId) && (anySeed || seed.videoId.startsWith('src:'))) {
    seed = queue
      .slice(0, index)
      .reverse()
      .find((e) => seedable(e.track.videoId))?.track;
  }
  if (!playing || !seed || exhaustedSeeds.has(seed.videoId)) return Promise.resolve();
  if (!force && autoplaySeed === seed.videoId) return Promise.resolve();
  autoplaySeed = seed.videoId;
  refilling ??= (async () => {
    try {
      const { fetchRadio } = await import('@/data/music/api');
      const { candidates, seedIsVideo } = await fetchRadio(seed.videoId);
      const current = usePlayer.getState();
      const extra = extendStation(
        current.queue.map((e) => e.track),
        candidates,
        needed,
        // Music-only stations stay on catalogue cuts even when a video seeded them.
        seedIsVideo && !musicOnlyActive(),
      );
      if (!extra.length) {
        exhaustedSeeds.add(seed.videoId);
        return;
      }
      const source: QueueSource = { title: `${seed.title} Radio`, type: 'radio', id: `RDAMVM${seed.videoId}` };
      // Still on the same track? One that moved on gets its own top-up.
      if (current.queue[current.index]?.track.videoId !== playing.videoId || !current.autoplay) {
        autoplaySeed = null;
        return;
      }
      usePlayer.setState({ queue: [...current.queue, ...extra.map((t) => asEntry(t, 'autoplay', source))] });
      trackLog.i(`AutoPlay added ${extra.length} tracks from ${seed.title}'s radio`, seed.videoId);
    } catch (error) {
      trackLog.w(`AutoPlay couldn't load the radio: ${String(error)}`, seed.videoId);
      autoplaySeed = null;
    } finally {
      refilling = null;
    }
  })();
  return refilling;
}

/** How often an empty AutoPlay is asked for again while a track plays. */
const EMPTY_RETRY_MS = 15_000;
let lastEmptyRetry = 0;

/**
 * The watchdog for an AutoPlay that is on but has nothing after the playing
 * track. A top-up runs only when a track starts, so a radio that failed to
 * load (a network blip, the extension not ready yet), one dropped because the
 * track changed while it loaded, or a seed whose radio had nothing new left
 * the queue empty until the music stopped. Called as the track plays.
 */
function ensureAutoplay() {
  const { autoplay, repeat, queue, index, status } = usePlayer.getState();
  if (!autoplay || repeat !== 'off' || index < 0 || status !== 'playing' || partyHooks?.inParty()) return;
  if (index + 1 < queue.length || refilling) return;
  // Only addon rows so far: no YouTube radio to ask for (refillAutoplay's seed).
  if (queue.slice(0, index + 1).every((e) => e.track.videoId.startsWith('src:'))) return;
  const now = Date.now();
  if (now - lastEmptyRetry < EMPTY_RETRY_MS) return;
  lastEmptyRetry = now;
  trackLog.i('AutoPlay is on but nothing is queued; asking for the radio again', queue[index]?.track.videoId ?? null);
  void refillAutoplay(true, true);
}

// ---- Crossfade ----------------------------------------------------------------------

const FADE_STEP_MS = 20;
const PRELOAD_LEAD_SEC = 8;

let fade: { token: number; frame: number; pending: boolean } | null = null;
let fadePreload: {
  token: number;
  entryId: string;
  videoId: string;
  status: 'loading' | 'ready';
  track: LoadedTrack | null;
} | null = null;
let fadeWatcher: number | null = null;

function stopFadeWatcher() {
  if (fadeWatcher !== null) {
    window.clearInterval(fadeWatcher);
    fadeWatcher = null;
  }
}

function waitForAudioReady(audio: HTMLAudioElement, timeoutMs = 3000): Promise<void> {
  if (audio.readyState >= HTMLMediaElement.HAVE_FUTURE_DATA) return Promise.resolve();
  return new Promise((resolve) => {
    let settled = false;
    const finish = () => {
      if (settled) return;
      settled = true;
      window.clearTimeout(timer);
      audio.removeEventListener('canplay', finish);
      audio.removeEventListener('canplaythrough', finish);
      audio.removeEventListener('loadeddata', finish);
      resolve();
    };
    const timer = window.setTimeout(finish, timeoutMs);
    audio.addEventListener('canplay', finish, { once: true });
    audio.addEventListener('canplaythrough', finish, { once: true });
    audio.addEventListener('loadeddata', finish, { once: true });
  });
}

function cancelCrossfade() {
  stopFadeWatcher();
  if (fadePreload) {
    fadePreload = null;
    loadToken++;
    if (decks) void decks[1 - active]!.engine.stop().catch(() => {});
  }
  if (!fade) return;
  clearTimeout(fade.frame);
  const wasPending = fade.pending;
  fade = null;
  if (!decks) return;
  void decks[1 - active]!.engine.stop().catch(() => {});
  decks[active]!.gain = 1;
  applyVolumes();
  if (wasPending) loadToken++;
}

/**
 * Preloads the next track ahead of the crossfade window on the spare `<audio>` deck
 * without touching the active WASAPI/audio stream, then blends smoothly with an
 * equal-power curve once within `crossfadeSec` of the end.
 */
function maybeCrossfade() {
  const state = usePlayer.getState();
  if (!decks || fade || !state.crossfadeSec || state.status !== 'playing') return;
  const front = decks[active]!;
  const frontPos = front.engine.positionSec;
  const frontDur = front.engine.isNativeAddon ? (latestNativeAudio?.durationSec ?? 0) : front.audio.duration;
  const remaining = frontDur - frontPos;
  if (!Number.isFinite(remaining) || remaining <= 0.15) return;

  const plan = planNext(true);
  if (!plan || plan.kind !== 'index') return;
  const entry = plan.queue[plan.index]!;

  // Prefer Music Only: wait for the song before starting the next track, never the video.
  if (musicOnlyActive() && !musicOnlyAnswered.has(entry.track.videoId)) {
    void convertMusicOnly(plan.index);
    return;
  }

  const back = decks[1 - active]!;

  // 1. Preload silently ahead of the crossfade window so audio frames are ready at the boundary.
  if (!fadePreload || fadePreload.entryId !== entry.entryId || fadePreload.videoId !== entry.track.videoId) {
    if (remaining > state.crossfadeSec + PRELOAD_LEAD_SEC) return;
    const token = ++loadToken;
    fadePreload = { token, entryId: entry.entryId, videoId: entry.track.videoId, status: 'loading', track: null };
    back.gain = 0;
    applyVolumes();
    if (!fadeWatcher) {
      fadeWatcher = window.setInterval(() => maybeCrossfade(), 120);
    }
    back.engine
      .load(entry.track.videoId, {
        autoplay: false,
        meta: metaOf(entry.track),
        inParty: inParty(),
        youtubeOnly: !entry.track.videoId.startsWith('src:'),
      })
      .then(async (track) => {
        if (!fadePreload || fadePreload.token !== token || !decks) return;
        if (!back.engine.isNativeAddon) {
          await waitForAudioReady(back.audio);
        }
        if (!fadePreload || fadePreload.token !== token || !decks) return;
        fadePreload.track = track;
        fadePreload.status = 'ready';
        maybeCrossfade();
      })
      .catch((error: unknown) => {
        if (!fadePreload || fadePreload.token !== token) return;
        trackLog.w(`crossfade preload failed: ${String(error)}`, entry.track.videoId);
        fadePreload = null;
        stopFadeWatcher();
        back.gain = 1;
        void back.engine.stop().catch(() => {});
        applyVolumes();
      });
    return;
  }

  if (fadePreload.status !== 'ready' || !fadePreload.track) return;
  if (remaining > state.crossfadeSec) return;

  // 2. Start the preloaded track silently and begin the equal-power overlap ramp.
  const preloaded = fadePreload;
  fadePreload = null;
  stopFadeWatcher();
  const track = preloaded.track!;
  const token = preloaded.token;
  fade = { token, frame: 0, pending: true };
  back.gain = 0;
  applyVolumes();
  trackLog.i(`crossfading into the next track over ${Math.min(remaining, state.crossfadeSec).toFixed(1)}s`, entry.track.videoId);

  const beginRamp = () => {
    if (!fade || fade.token !== token || !decks) return;
    fade.pending = false;
    const from = front;
    const to = back;
    active = 1 - active;
    usePlayer.setState((s) => ({ queue: plan.queue, index: plan.index, deck: s.deck + 1, status: 'playing' }));
    applyTrack(track, entry.track);
    afterTrackStarted();

    const fromDuration = from.engine.isNativeAddon ? (latestNativeAudio?.durationSec ?? 0) : from.audio.duration;
    const fromEnded = () => (from.engine.isNativeAddon ? latestNativeAudio?.status === 'ended' : from.audio.ended);
    const length =
      Math.max(0.5, Math.min(Math.max(0.5, fromDuration - from.engine.positionSec), usePlayer.getState().crossfadeSec)) * 1000;
    const started = performance.now();
    const step = () => {
      if (!fade || fade.token !== token) return;
      const t = Math.min(1, (performance.now() - started) / length);
      // Equal-power: the combined loudness stays smooth across the overlap.
      from.gain = Math.cos((t * Math.PI) / 2);
      to.gain = Math.sin((t * Math.PI) / 2);
      applyVolumes();
      if (t < 1 && !fromEnded()) {
        fade.frame = window.setTimeout(step, FADE_STEP_MS);
      } else {
        fade = null;
        to.gain = 1;
        from.gain = 1;
        if (!to.engine.isNativeAddon) latestNativeAudio = null;
        void from.engine.stop()
          .catch(() => {})
          .finally(() => {
            applyVolumes();
            if (!inParty() && !entry.track.videoId.startsWith('src:') && decks?.[active] === to) {
              void to.engine.upgradeNow().catch(() => {});
            }
          });
        applyVolumes();
      }
    };
    step();
  };

  if (back.engine.isNativeAddon && desktop?.audio) {
    void desktop.audio.setPaused(false).then(beginRamp).catch(() => cancelCrossfade());
  } else {
    void back.audio
      .play()
      .then(beginRamp)
      .catch((error: unknown) => {
        if (!fade || fade.token !== token) return;
        trackLog.w(`crossfade play() failed: ${String(error)}`, entry.track.videoId);
        cancelCrossfade();
        const frontEnded = front.engine.isNativeAddon ? latestNativeAudio?.status === 'ended' : front.audio.ended;
        if (frontEnded) void advance(true);
      });
  }
}

// ---- Seamless Source Upgrade & Revert Merger (Equal-Power Crossfade) -------------------

/** Transition duration T (in seconds) for merging a normal source into an upgraded lossless source. */
const SOURCE_MERGE_DURATION_SEC = 0.75;
const MERGE_STEP_MS = 16;

function waitForAudioSeek(audio: HTMLAudioElement, targetSec: number, timeoutMs = 2500): Promise<void> {
  return new Promise((resolve) => {
    let settled = false;
    const finish = () => {
      if (settled) return;
      settled = true;
      window.clearTimeout(timer);
      audio.removeEventListener('seeked', finish);
      audio.removeEventListener('canplay', finish);
      resolve();
    };
    const timer = window.setTimeout(finish, timeoutMs);
    audio.addEventListener('seeked', finish, { once: true });
    audio.currentTime = Math.max(0, targetSec);
    if (!audio.seeking && audio.readyState >= HTMLMediaElement.HAVE_FUTURE_DATA) finish();
  });
}

async function swapSourceUpgrade(
  fromDeck: Deck,
  videoId: string,
  meta: TrackMeta,
  stream: ResolvedAddonStream,
): Promise<SourceMergeResult> {
  if (!decks || decks[active] !== fromDeck || fade) {
    return 'unavailable';
  }
  const front = fromDeck;
  const back = decks[1 - active]!;
  const token = ++loadToken;
  fade = { token, frame: 0, pending: true };
  back.gain = 0;
  applyVolumes();

  const initialAt = front.audio.currentTime;
  trackLog.i(`merging ${summary(stream.format)} from ${stream.sourceName} via equal-power crossfade at ${initialAt.toFixed(1)}s`, videoId);

  const referenceUrl = await front.engine.directAudioReferenceUrl(videoId).catch(() => null);
  if (!fade || fade.token !== token || !decks || decks[active] !== front) {
    back.gain = 1;
    void back.engine.stop().catch(() => {});
    applyVolumes();
    return 'cancelled';
  }

  let track: LoadedTrack;
  try {
    track = await back.engine.loadAddonStream(videoId, stream, meta, initialAt, false, referenceUrl);
  } catch (error) {
    if (fade?.token === token) {
      fade = null;
      back.gain = 1;
      void back.engine.stop().catch(() => {});
      applyVolumes();
      return 'failed';
    }
    trackLog.d(`source merge aborted during load (${String(error)})`, videoId);
    return 'cancelled';
  }

  if (!fade || fade.token !== token || !decks || decks[active] !== front) {
    back.gain = 1;
    void back.engine.stop().catch(() => {});
    applyVolumes();
    return 'cancelled';
  }

  let offsetSec = alignmentOffsets.get(videoId) ?? 0;
  if (typeof track.alignmentOffsetMs === 'number') {
    offsetSec = track.alignmentOffsetMs / 1000;
    alignmentOffsets.set(videoId, offsetSec);
    if (Math.abs(track.alignmentOffsetMs) >= 20) {
      trackLog.i(`aligned ${stream.sourceName} to YouTube (${track.alignmentOffsetMs > 0 ? '+' : ''}${track.alignmentOffsetMs}ms)`, videoId);
    }
  }

  back.gain = 0;
  applyVolumes();

  const wasPlaying = !front.audio.paused;
  if (!back.engine.isNativeAddon) {
    const targetSec = Math.max(0, front.audio.currentTime + offsetSec);
    const driftSec = Math.abs(back.audio.currentTime - targetSec);
    if (driftSec > 0.03) {
      await waitForAudioSeek(back.audio, targetSec);
    }
  } else if (desktop?.audio) {
    const targetSec = Math.max(0, front.audio.currentTime + offsetSec);
    const driftSec = Math.abs(back.engine.positionSec - targetSec);
    if (driftSec > 0.025) {
      let seeked = await desktop.audio.seek(targetSec);
      const liveExpected = Math.max(0, front.audio.currentTime + offsetSec);
      if (Math.abs(seeked.positionSec - liveExpected) > 0.03) {
        seeked = await desktop.audio.seek(liveExpected + 0.015);
      }
      latestNativeAudio = seeked;
      latestNativeAudioAtMs = performance.now();
    }
  }

  if (!fade || fade.token !== token || !decks || decks[active] !== front) {
    back.gain = 1;
    void back.engine.stop().catch(() => {});
    applyVolumes();
    return 'cancelled';
  }

  const stillPlaying = !front.audio.paused;
  if (stillPlaying) {
    if (back.engine.isNativeAddon && desktop?.audio) {
      const startedState = await desktop.audio.setPaused(false);
      latestNativeAudio = startedState;
      latestNativeAudioAtMs = performance.now();
    } else {
      try {
        await back.audio.play();
      } catch (error: unknown) {
        if (error instanceof DOMException && error.name === 'NotAllowedError') {
          trackLog.w('autoplay was blocked by the browser during source merge', videoId);
        } else {
          if (fade?.token === token) {
            fade = null;
            back.gain = 1;
            void back.engine.stop().catch(() => {});
            applyVolumes();
            return 'failed';
          }
          return 'cancelled';
        }
      }
      const liveTarget = Math.max(0, front.audio.currentTime + offsetSec);
      const postPlayDrift = Math.abs(back.audio.currentTime - liveTarget);
      if (postPlayDrift > 0.04) {
        back.audio.currentTime = liveTarget;
      }
    }
  }

  fade.pending = false;
  playheadJumpSeq++;
  const from = front;
  const to = back;
  active = 1 - active;
  if (!to.engine.isNativeAddon) {
    latestNativeAudio = null;
  }
  const { queue, index } = usePlayer.getState();
  const entry = queue[index];
  usePlayer.setState((s) => ({ deck: s.deck + 1, status: stillPlaying ? 'playing' : 'paused' }));
  applyTrack(track, entry?.track.videoId === track.videoId ? entry.track : undefined);

  const finish = () => {
    fade = null;
    to.gain = 1;
    from.gain = 1;
    void from.engine.stop().catch(() => {});
    applyVolumes();
  };

  if (!stillPlaying || !wasPlaying) {
    finish();
    return 'merged';
  }

  const wallStarted = performance.now();
  const maxWallMs = (SOURCE_MERGE_DURATION_SEC + 2) * 1000;

  const step = () => {
    if (!fade || fade.token !== token) return;
    const elapsedSec = (performance.now() - wallStarted) / 1000;
    const { u, gainA, gainB } = equalPowerCrossfade(elapsedSec, 0, SOURCE_MERGE_DURATION_SEC);
    from.gain = gainA;
    to.gain = gainB;
    applyVolumes();
    if (u < 1 && !from.audio.ended && performance.now() - wallStarted < maxWallMs) {
      fade.frame = window.setTimeout(step, MERGE_STEP_MS);
    } else {
      finish();
    }
  };
  step();
  return 'merged';
}

async function swapSourceRevert(
  fromDeck: Deck,
  videoId: string,
  meta: TrackMeta | null,
  addonStream: ResolvedAddonStream,
): Promise<SourceMergeResult> {
  if (!decks || decks[active] !== fromDeck || fade) {
    return 'unavailable';
  }
  const front = fromDeck;
  const back = decks[1 - active]!;
  const token = ++loadToken;
  fade = { token, frame: 0, pending: true };
  back.gain = 0;
  applyVolumes();

  let offsetSec = alignmentOffsets.get(videoId) ?? 0;
  const initialAt = Math.max(0, front.engine.positionSec - offsetSec);
  trackLog.i(`reverting seamlessly to YouTube at ${initialAt.toFixed(1)}s`, videoId);

  let track: LoadedTrack;
  try {
    track = await back.engine.load(videoId, { startSec: initialAt, autoplay: false, meta, youtubeOnly: true });
  } catch (error) {
    if (fade?.token === token) {
      fade = null;
      back.gain = 1;
      void back.engine.stop().catch(() => {});
      applyVolumes();
      return 'failed';
    }
    return 'cancelled';
  }

  if (!fade || fade.token !== token || !decks || decks[active] !== front) {
    back.gain = 1;
    void back.engine.stop().catch(() => {});
    applyVolumes();
    return 'cancelled';
  }

  // If the track started directly on lossless, measure alignment against the cached addon file now.
  if (!alignmentOffsets.has(videoId) && desktop?.audio?.measureAlignment) {
    const refUrl = await back.engine.directAudioReferenceUrl(videoId).catch(() => null);
    if (refUrl && fade && fade.token === token && decks?.[active] === front) {
      const measuredMs = await desktop.audio
        .measureAlignment({
          url: addonStream.url,
          transport: addonStream.transport,
          codecHint: addonStream.format.codec,
          referenceUrl: refUrl,
          videoId,
        })
        .catch(() => null);
      if (typeof measuredMs === 'number') {
        offsetSec = measuredMs / 1000;
        alignmentOffsets.set(videoId, offsetSec);
        if (Math.abs(measuredMs) >= 20) {
          trackLog.i(`aligned YouTube revert (${measuredMs > 0 ? '-' : '+'}${Math.abs(measuredMs)}ms)`, videoId);
        }
      }
    }
  }

  if (!fade || fade.token !== token || !decks || decks[active] !== front) {
    back.gain = 1;
    void back.engine.stop().catch(() => {});
    applyVolumes();
    return 'cancelled';
  }

  const wasPlaying = !front.engine.isPaused;
  const targetAt = Math.max(0, front.engine.positionSec - offsetSec);
  if (Math.abs(back.audio.currentTime - targetAt) > 0.03) {
    await waitForAudioSeek(back.audio, targetAt);
  }

  if (!fade || fade.token !== token || !decks || decks[active] !== front) {
    back.gain = 1;
    void back.engine.stop().catch(() => {});
    applyVolumes();
    return 'cancelled';
  }

  const stillPlaying = !front.engine.isPaused;
  if (stillPlaying) {
    try {
      await back.audio.play();
    } catch (error: unknown) {
      if (error instanceof DOMException && error.name === 'NotAllowedError') {
        trackLog.w('autoplay was blocked by the browser during revert', videoId);
      } else {
        if (fade?.token === token) {
          fade = null;
          back.gain = 1;
          void back.engine.stop().catch(() => {});
          applyVolumes();
          return 'failed';
        }
        return 'cancelled';
      }
    }
    const liveTarget = Math.max(0, front.engine.positionSec - offsetSec);
    if (Math.abs(back.audio.currentTime - liveTarget) > 0.04) {
      back.audio.currentTime = liveTarget;
    }
  }

  fade.pending = false;
  playheadJumpSeq++;
  const from = front;
  const to = back;
  active = 1 - active;
  if (!to.engine.isNativeAddon) {
    latestNativeAudio = null;
  }
  const { queue, index } = usePlayer.getState();
  const entry = queue[index];
  usePlayer.setState((s) => ({ deck: s.deck + 1, status: stillPlaying ? 'playing' : 'paused' }));
  applyTrack(track, entry?.track.videoId === track.videoId ? entry.track : undefined);

  const finish = () => {
    fade = null;
    to.gain = 1;
    from.gain = 1;
    void from.engine.stop().catch(() => {});
    applyVolumes();
  };

  if (!stillPlaying || !wasPlaying) {
    finish();
    return 'merged';
  }

  const wallStarted = performance.now();
  const maxWallMs = (SOURCE_MERGE_DURATION_SEC + 2) * 1000;
  const fromEnded = () => (from.engine.isNativeAddon ? latestNativeAudio?.status === 'ended' : from.audio.ended);

  const step = () => {
    if (!fade || fade.token !== token) return;
    const elapsedSec = (performance.now() - wallStarted) / 1000;
    const { u, gainA, gainB } = equalPowerCrossfade(elapsedSec, 0, SOURCE_MERGE_DURATION_SEC);
    from.gain = gainA;
    to.gain = gainB;
    applyVolumes();
    if (u < 1 && !fromEnded() && performance.now() - wallStarted < maxWallMs) {
      fade.frame = window.setTimeout(step, MERGE_STEP_MS);
    } else {
      finish();
    }
  };
  step();
  return 'merged';
}

function applyTrack(track: LoadedTrack, from?: Track, aliasVideoIds?: string[]) {
  const activeEntry = usePlayer.getState().queue[usePlayer.getState().index];
  const resolvedAliases = aliasVideoIds ?? (activeEntry?.track.videoId === track.videoId ? activeEntry.aliasVideoIds : undefined);
  const nowPlaying: NowPlaying = {
    videoId: track.videoId,
    aliasVideoIds: resolvedAliases,
    // YouTube Music metadata (from the queue) beats the video's own title.
    title: from?.title || track.title,
    // Auto-generated YouTube channels are named "Artist - Topic".
    artist: (from && artistNames(from)) || track.author.replace(/ - Topic$/, ''),
    artworkUrl: from?.thumbnail ?? track.thumbnails[0]?.url ?? null,
    durationSec: track.durationSec || from?.durationSec || 0,
    streamInfo: `${track.format} via ${track.client}`,
    stream: { ...track.stream, client: track.client },
    format: track.format,
    loudnessDb: track.loudnessDb,
  };
  usePlayer.setState({ nowPlaying, error: null });
  updateMediaSession(nowPlaying);
  followVideo();
}

/** A music video's picture follows the deck in front (playback/youtube/videoDeck.ts, loaded with the engine). */
function followVideo() {
  const deck = decks?.[active];
  if (!deck) return;
  void import('@/playback/youtube/videoDeck').then((m) => m.followVideo(deck.engine, deck.audio));
}

const endedListeners = new Set<() => void>();
/** Called when the track in front plays to its end, before the queue moves on; a repeat-one loop included. */
export function onTrackEnded(listener: () => void): () => void {
  endedListeners.add(listener);
  return () => endedListeners.delete(listener);
}

/** The elements' own events are the source of truth for play state; only the deck in front speaks. */
function bindElement(deck: Deck, n: number) {
  const element = deck.audio;
  const inFront = () => active === n;
  const set = (status: PlayerStatus) => {
    if (!inFront()) return;
    if (prefetching && !prefetching.startPlay) return;
    if (usePlayer.getState().status === 'error' && status !== 'playing') return;
    usePlayer.setState({ status });
  };
  element.addEventListener('playing', () => set('playing'));
  element.addEventListener('pause', () => {
    if (!element.ended) set('paused');
  });
  element.addEventListener('waiting', () => set('buffering'));
  element.addEventListener('ended', () => {
    if (!inFront()) return;
    endedListeners.forEach((listener) => listener());
    if (fade?.pending) cancelCrossfade();
    // The queue moving on by itself is the user's intent, as far as a party is concerned.
    void advance(true).then(intent);
  });
  element.addEventListener('timeupdate', () => {
    if (!inFront()) return;
    maybeCrossfade();
    ensureAutoplay();
  });
  for (const event of ['durationchange', 'ratechange', 'seeked'] as const) {
    element.addEventListener(event, () => {
      if (inFront()) updatePositionState();
    });
  }
  element.addEventListener('play', () => {
    if (inFront() && 'mediaSession' in navigator) navigator.mediaSession.playbackState = 'playing';
  });
  element.addEventListener('pause', () => {
    if (inFront() && 'mediaSession' in navigator) navigator.mediaSession.playbackState = 'paused';
  });
}

// ---- Media Session (prompt §5.2 step 6) ---------------------------------------------

let handlersBound = false;

function updateMediaSession(track: NowPlaying | null) {
  if (!('mediaSession' in navigator)) return;
  const session = navigator.mediaSession;
  if (!track) {
    session.metadata = null;
    return;
  }
  session.metadata = new MediaMetadata({
    title: track.title,
    artist: track.artist,
    artwork: track.artworkUrl
      ? [96, 256, 512].map((px) => ({ src: artworkAtPixels(track.artworkUrl!, px), sizes: `${px}x${px}` }))
      : [],
  });

  if (handlersBound) return;
  handlersBound = true;
  const handle = (action: MediaSessionAction, handler: MediaSessionActionHandler | null) => {
    try {
      session.setActionHandler(action, handler);
    } catch {
      // Not every browser knows every action.
    }
  };
  const player = () => usePlayer.getState();
  // Through the store, so a party hears about them like any other press.
  // A loop mix holds the elements paused while it plays: that's playing, for the keys.
  const sounding = () =>
    Boolean(activeIsNative() ? latestNativeAudio?.status === 'playing' : getAudio()?.paused === false);
  handle('play', () => !sounding() && player().togglePlay());
  handle('pause', () => sounding() && player().togglePlay());
  handle('seekto', (details) => {
    if (details.seekTime !== undefined) player().seek(details.seekTime);
  });
  handle('seekbackward', (details) => player().seek((getPlayhead()?.sec ?? getAudio()?.currentTime ?? 0) - (details.seekOffset ?? 10)));
  handle('seekforward', (details) => player().seek((getPlayhead()?.sec ?? getAudio()?.currentTime ?? 0) + (details.seekOffset ?? 10)));
  handle('previoustrack', () => player().previous());
  handle('nexttrack', () => player().next());
}

function updatePositionState() {
  const audio = getAudio();
  if (!audio || !('mediaSession' in navigator) || !Number.isFinite(audio.duration) || audio.duration <= 0) return;
  try {
    navigator.mediaSession.setPositionState({
      duration: audio.duration,
      playbackRate: audio.playbackRate,
      position: Math.min(audio.currentTime, audio.duration),
    });
  } catch {
    // Position past duration during a seek; the next event corrects it.
  }
}

// ---- The party's door (party/partySync.ts): moves the player, reports nothing ----------

const PARTY_SOURCE: QueueSource = { title: 'Listen Together', type: 'queue' };

export const partyPlayer = {
  /** Puts the party's running order on the player at [index], at [startSec]; starts it only when [play]. */
  load(tracks: Track[], tiers: ('user' | 'autoplay')[], index: number, startSec: number, play: boolean): Promise<void> {
    canonical = null;
    usePlayer.setState({ queue: tracks.map((t, i) => asEntry(t, tiers[i] ?? 'user', PARTY_SOURCE)) });
    return startAt(index, { startSec, autoplay: play });
  },
  play(): void {
    const audio = getAudio();
    if (audio?.paused) void audio.play().catch((e: unknown) => trackLog.w(`party play() refused: ${String(e)}`));
  },
  pause(): void {
    const audio = getAudio();
    if (audio && !audio.paused) {
      cancelCrossfade();
      audio.pause();
    }
  },
  seekTo(seconds: number): void {
    const audio = getAudio();
    if (!audio) return;
    cancelCrossfade();
    audio.currentTime = Math.max(0, seconds);
    updatePositionState();
  },
  /** Replaces everything after the playing track; the playing track is left alone. */
  setUpcoming(tracks: Track[], tiers: ('user' | 'autoplay')[]): void {
    const { queue, index } = usePlayer.getState();
    if (index < 0) return;
    usePlayer.setState({ queue: [...queue.slice(0, index + 1), ...tracks.map((t, i) => asEntry(t, tiers[i] ?? 'user', PARTY_SOURCE))] });
  },
};

/**
 * Restores the last played track in a paused state at [positionSec] so the user
 * can continue from where they left off. Does nothing if playback has already begun.
 */
export function restoreLastPlayback({
  track,
  positionSec,
  source,
  replace = false,
}: {
  track: Track;
  positionSec: number;
  source?: QueueSource | null;
  replace?: boolean;
}): boolean {
  const state = usePlayer.getState();
  if (!replace && (state.nowPlaying !== null || state.queue.length > 0)) return false;
  prefetching = null;
  prefetchedVideoId = null;
  const duration = track.durationSec ?? 0;
  const clamped = duration > 0 ? Math.max(0, Math.min(positionSec, duration)) : Math.max(0, positionSec);
  restoredPositionSec = clamped;
  const nowPlaying = hintOf(track);
  usePlayer.setState((s) => ({
    queue: [asEntry(track, 'context', source ?? { title: 'Continue Listening', type: 'other' })],
    index: 0,
    nowPlaying,
    status: 'paused',
    error: null,
    deck: s.deck + 1,
  }));
  updateMediaSession(nowPlaying);
  return true;
}

function bindDesktopTelemetry() {
  if (desktopTelemetryBound) return;
  desktopTelemetryBound = true;

  const pushSmtc = () => {
    if (!desktop?.smtc) return;
    const s = usePlayer.getState();
    if (!s.nowPlaying) return;
    const entry = s.queue[s.index]?.track;
    void desktop.smtc.update({
      title: s.nowPlaying.title,
      artist: s.nowPlaying.artist,
      album: entry?.album?.name ?? null,
      artworkUrl: s.nowPlaying.artworkUrl,
      playing: s.status === 'playing',
    });
  };

  const pushSample = () => {
    if (!desktop?.replay) return;
    const s = usePlayer.getState();
    if (s.status !== 'playing' || !s.nowPlaying) return;
    const entry = s.queue[s.index]?.track;
    void desktop.replay.recordSample({
      videoId: s.nowPlaying.videoId,
      title: s.nowPlaying.title,
      artist: s.nowPlaying.artist,
      albumName: entry?.album?.name ?? null,
      albumId: entry?.album?.id ?? null,
      artistId: entry?.artists[0]?.id ?? null,
      thumbnailUrl: s.nowPlaying.artworkUrl,
      durationMs: Math.round((s.nowPlaying.durationSec || entry?.durationSec || 0) * 1000),
    });
  };

  usePlayer.subscribe((s, prev) => {
    if (s.nowPlaying !== prev.nowPlaying || s.status !== prev.status) {
      pushSmtc();
      if (s.status === 'playing' && prev.status !== 'playing') {
        pushSample();
      } else if (s.status !== 'playing' && prev.status === 'playing') {
        void desktop?.replay?.stopRecorder();
      }
    }
  });

  if (typeof window !== 'undefined' && desktop?.replay) {
    window.setInterval(pushSample, 5_000);
  }
}

if (typeof window !== 'undefined' && (desktop?.replay || desktop?.smtc)) {
  bindDesktopTelemetry();
}

/**
 * Quietly resolves and buffers the restored/synced track on the front deck
 * (with autoplay off) so clicking Play starts playback immediately.
 */
export async function prefetchRestoredTrack(): Promise<void> {
  const { queue, index, nowPlaying, status } = usePlayer.getState();
  if (!nowPlaying || index < 0 || status !== 'paused' || !extensionReady()) return;
  let entry = queue[index];
  if (!entry || entry.track.videoId !== nowPlaying.videoId) return;
  if (prefetchedVideoId === entry.track.videoId || prefetching?.videoId === entry.track.videoId) return;

  const token = ++loadToken;
  const job = { token, videoId: entry.track.videoId, startPlay: false, seekToSec: null as number | null };
  prefetching = job;
  const startSec = restoredPositionSec ?? 0;

  try {
    if (musicOnlyActive()) {
      await convertMusicOnly(index);
      if (token !== loadToken) return;
      const converted = usePlayer.getState().queue[index];
      if (!converted) return;
      if (converted.track.videoId !== entry.track.videoId) {
        entry = converted;
        job.videoId = entry.track.videoId;
        applyingPrefetch = true;
        try {
          usePlayer.setState({ nowPlaying: hintOf(entry.track) });
          updateMediaSession(usePlayer.getState().nowPlaying);
        } finally {
          applyingPrefetch = false;
        }
      }
    }

    const all = await getDecks();
    if (token !== loadToken) return;
    const deck = all[active]!;
    all[1 - active]!.engine.stop().catch(() => {});
    deck.gain = 1;
    applyVolumes();
    const track = await deck.engine.load(entry.track.videoId, { startSec, autoplay: false });
    if (token !== loadToken) return;

    if (job.seekToSec !== null) deck.audio.currentTime = job.seekToSec;
    const shouldPlay = job.startPlay;
    prefetching = null;
    prefetchedVideoId = entry.track.videoId;
    restoredPositionSec = null;

    applyingPrefetch = true;
    try {
      applyTrack(track, entry.track);
      if (shouldPlay && !partyHooks?.shouldDeferPlay()) {
        void deck.audio.play().catch((e: unknown) => trackLog.w(`play() refused: ${String(e)}`));
      } else {
        usePlayer.setState((s) => ({ status: 'paused', deck: s.deck + 1 }));
      }
    } finally {
      applyingPrefetch = false;
    }

    afterTrackStarted();
    convertNextMusicOnly();
  } catch (error) {
    if (prefetching === job) prefetching = null;
    if (!(error instanceof Error && error.name === 'SupersededError')) {
      trackLog.d(`prefetch skipped: ${String(error)}`, entry.track.videoId);
    }
  }
}
