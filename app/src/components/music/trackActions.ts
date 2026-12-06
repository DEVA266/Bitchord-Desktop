import { best, queries, type MatchTarget } from '@/data/match/trackMatcher';
import { fetchRadio, findArtistPageId, searchSongs } from '@/data/music/api';
import type { ArtistRef, Track } from '@/data/music/types';
import { artistCredits } from '@/lib/artistCredits';
import { extendStation } from '@/playback/queue/builder';
import { albumPageFor, artistPageFor } from '@/shell/nowPlayingLinks';
import type { QueueSource } from '@/playback/queue/timeline';
import { usePlayer } from '@/state/player';
import { albumHref, artistHref } from './links';

const RADIO_BATCH_LIMIT = 20;

export function getTrackArtistCredits(track: Track): ArtistRef[] {
  const artistNames = track.artists.map((a) => a.name).filter(Boolean).join(', ');
  return artistCredits(artistNames, track.artists);
}

/** Synchronous album path when an external non-addon album id is already present on the track. */
export function immediateAlbumRoute(track: Track): string | null {
  if (track.album?.id && !track.album.id.startsWith('src:')) {
    return albumHref(track.album.id);
  }
  return null;
}

/** Resolves the best album route for [track], falling back to a search page when unlinked. */
export async function resolveAlbumRoute(track: Track): Promise<string> {
  const immediate = immediateAlbumRoute(track);
  if (immediate) return immediate;

  const artistNames = track.artists.map((a) => a.name).filter(Boolean).join(', ');
  const fallbackQuery =
    track.album?.name?.trim() || [track.title, artistNames].filter(Boolean).join(' ').trim();

  if (track.videoId.startsWith('src:')) {
    return `/search?q=${encodeURIComponent(fallbackQuery || track.title)}`;
  }

  try {
    return await albumPageFor(track.videoId, track.album, fallbackQuery);
  } catch {
    return `/search?q=${encodeURIComponent(fallbackQuery || track.title)}`;
  }
}

/** Synchronous artist path when the chosen credit already carries a non-addon channel id. */
export function immediateArtistRoute(credit: ArtistRef): string | null {
  if (credit.id && !credit.id.startsWith('src:')) {
    return artistHref(credit.id);
  }
  return null;
}

/** Resolves the artist page route for [credit] on [track], falling back to search. */
export async function resolveArtistRoute(track: Track, credit: ArtistRef | null): Promise<string> {
  if (credit) {
    const immediate = immediateArtistRoute(credit);
    if (immediate) return immediate;
  }

  const artistName = credit?.name?.trim() || track.artists[0]?.name?.trim() || '';
  if (!artistName) {
    return `/search?q=${encodeURIComponent(track.title)}`;
  }

  try {
    if (track.videoId.startsWith('src:')) {
      const id = await findArtistPageId(artistName);
      return artistHref(id) ?? `/search?q=${encodeURIComponent(artistName)}`;
    }
    return await artistPageFor(track.videoId, credit ?? { name: artistName, id: null });
  } catch {
    return `/search?q=${encodeURIComponent(artistName)}`;
  }
}

async function resolveSeedVideoId(track: Track): Promise<string | null> {
  if (!track.videoId.startsWith('src:')) return track.videoId;

  const target: MatchTarget = {
    title: track.title,
    artist: track.artists.map((a) => a.name).filter(Boolean).join(', '),
    durationSec: track.durationSec,
    album: track.album?.name ?? null,
    isVideo: false,
  };
  for (const q of queries(target)) {
    const candidates = await searchSongs(q).catch(() => []);
    if (!candidates.length) continue;
    const matchObjs = candidates.map((c) => ({
      title: c.title,
      artist: c.artists.map((a) => a.name).join(', '),
      durationSec: c.durationSec,
      album: c.album?.name ?? null,
      explicit: c.explicit,
    }));
    const matched = best(matchObjs, target);
    if (matched) {
      const idx = matchObjs.indexOf(matched);
      const found = idx >= 0 ? candidates[idx] : undefined;
      if (found) return found.videoId;
    }
    return candidates[0]!.videoId;
  }
  return null;
}

/**
 * Starts a radio station seeded on [track].
 *
 * When [track] is already active in the player, playback continues uninterrupted
 * while the upcoming queue is replaced by the generated radio tracks. Otherwise
 * playback starts immediately on [track] and populates the station queue.
 */
export async function startTrackRadio(track: Track): Promise<void> {
  const initialState = usePlayer.getState();
  const activeEntry = initialState.index >= 0 ? initialState.queue[initialState.index] : undefined;
  const sameCurrent = Boolean(
    activeEntry &&
      (activeEntry.track.videoId === track.videoId || initialState.nowPlaying?.videoId === track.videoId),
  );

  const seedHintId = track.videoId.startsWith('src:') ? null : track.videoId;
  const initialSource: QueueSource = {
    title: `${track.title} Radio`,
    type: 'radio',
    ...(seedHintId && { id: `RDAMVM${seedHintId}` }),
  };

  if (!sameCurrent) {
    initialState.playTrack(track, initialSource);
  }
  usePlayer.getState().setAutoplay(true);

  const seedVideoId = await resolveSeedVideoId(track).catch(() => null);
  if (!seedVideoId) return;

  const radio = await fetchRadio(seedVideoId).catch(() => null);
  if (!radio?.candidates.length) return;

  const stationSource: QueueSource = {
    title: `${track.title} Radio`,
    type: 'radio',
    id: `RDAMVM${seedVideoId}`,
  };
  const stationTracks = extendStation([track], radio.candidates, RADIO_BATCH_LIMIT, radio.seedIsVideo);
  if (!stationTracks.length) return;

  // Verify the user hasn't switched to a different track while radio candidates were loading.
  const latest = usePlayer.getState();
  const currentEntry = latest.index >= 0 ? latest.queue[latest.index] : undefined;
  const stillSame = Boolean(
    currentEntry &&
      (currentEntry.track.videoId === track.videoId || latest.nowPlaying?.videoId === track.videoId),
  );
  if (!stillSame) return;

  latest.clearUpNext();
  latest.playNext(stationTracks, stationSource);
}
