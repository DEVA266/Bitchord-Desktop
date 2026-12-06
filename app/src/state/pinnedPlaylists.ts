import { create } from 'zustand';
import type { MusicItem } from '@/data/music/types';

export interface PinnedPlaylist {
  id: string;
  title: string;
  subtitle: string;
  thumbnail: string | null;
  kind: 'playlist' | 'spotify-playlist';
}

interface PinnedPlaylistsState {
  pinned: PinnedPlaylist[];
  togglePin: (playlist: PinnedPlaylist) => void;
  unpin: (id: string) => void;
  movePin: (id: string, direction: -1 | 1) => void;
}

const STORAGE_KEY = 'bitchord:pinned-playlists';

function readInitial(): PinnedPlaylist[] {
  if (typeof localStorage === 'undefined') return [];
  try {
    const raw = localStorage.getItem(STORAGE_KEY);
    if (!raw) return [];
    const parsed: unknown = JSON.parse(raw);
    if (!Array.isArray(parsed)) return [];
    return parsed.filter(
      (x): x is PinnedPlaylist =>
        Boolean(x) &&
        typeof x === 'object' &&
        typeof (x as PinnedPlaylist).id === 'string' &&
        typeof (x as PinnedPlaylist).title === 'string' &&
        ((x as PinnedPlaylist).kind === 'playlist' || (x as PinnedPlaylist).kind === 'spotify-playlist'),
    );
  } catch {
    return [];
  }
}

function save(pinned: PinnedPlaylist[]) {
  if (typeof localStorage === 'undefined') return;
  try {
    localStorage.setItem(STORAGE_KEY, JSON.stringify(pinned));
  } catch {
    // Ignore storage quota errors.
  }
}

export const usePinnedPlaylists = create<PinnedPlaylistsState>()((set) => ({
  pinned: readInitial(),
  togglePin: (playlist) =>
    set((s) => {
      const exists = s.pinned.some((p) => p.id === playlist.id);
      const next = exists ? s.pinned.filter((p) => p.id !== playlist.id) : [playlist, ...s.pinned];
      save(next);
      return { pinned: next };
    }),
  unpin: (id) =>
    set((s) => {
      const next = s.pinned.filter((p) => p.id !== id);
      save(next);
      return { pinned: next };
    }),
  movePin: (id, direction) =>
    set((s) => {
      const idx = s.pinned.findIndex((p) => p.id === id);
      const target = idx + direction;
      if (idx < 0 || target < 0 || target >= s.pinned.length) return s;
      const next = [...s.pinned];
      const [moved] = next.splice(idx, 1);
      if (!moved) return s;
      next.splice(target, 0, moved);
      save(next);
      return { pinned: next };
    }),
}));

export type HomeSectionKey = 'recent' | 'pinned' | 'feed';
export const DEFAULT_HOME_ORDER: HomeSectionKey[] = ['pinned', 'recent', 'feed'];
const HOME_ORDER_KEY = 'bitchord:home-order';

function readHomeOrder(): HomeSectionKey[] {
  if (typeof localStorage === 'undefined') return DEFAULT_HOME_ORDER;
  try {
    const raw = localStorage.getItem(HOME_ORDER_KEY);
    if (!raw) return DEFAULT_HOME_ORDER;
    const parsed: unknown = JSON.parse(raw);
    if (!Array.isArray(parsed)) return DEFAULT_HOME_ORDER;
    const valid = parsed.filter((x): x is HomeSectionKey => x === 'recent' || x === 'pinned' || x === 'feed');
    const missing = DEFAULT_HOME_ORDER.filter((k) => !valid.includes(k));
    return [...new Set([...valid, ...missing])];
  } catch {
    return DEFAULT_HOME_ORDER;
  }
}

function saveHomeOrder(order: HomeSectionKey[]) {
  if (typeof localStorage === 'undefined') return;
  try {
    localStorage.setItem(HOME_ORDER_KEY, JSON.stringify(order));
  } catch {
    // Ignore storage quota errors.
  }
}

interface HomeLayoutState {
  order: HomeSectionKey[];
  moveSection: (key: HomeSectionKey, direction: -1 | 1) => void;
  resetOrder: () => void;
}

export const useHomeLayout = create<HomeLayoutState>()((set) => ({
  order: readHomeOrder(),
  moveSection: (key, direction) =>
    set((s) => {
      const idx = s.order.indexOf(key);
      const target = idx + direction;
      if (idx < 0 || target < 0 || target >= s.order.length) return s;
      const next = [...s.order];
      const [moved] = next.splice(idx, 1);
      if (!moved) return s;
      next.splice(target, 0, moved);
      saveHomeOrder(next);
      return { order: next };
    }),
  resetOrder: () => {
    saveHomeOrder(DEFAULT_HOME_ORDER);
    set({ order: DEFAULT_HOME_ORDER });
  },
}));

export function pinnedToMusicItem(p: PinnedPlaylist): MusicItem {
  return {
    kind: p.kind,
    id: p.id,
    title: p.title,
    subtitle: p.subtitle || 'Playlist',
    artists: [],
    album: null,
    thumbnail: p.thumbnail,
    wide: false,
    durationSec: null,
    explicit: false,
  };
}
