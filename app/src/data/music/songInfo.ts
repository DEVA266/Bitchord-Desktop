import { getMusicClient } from '@/playback/youtube/innertube';
import { fetchAlbum, fetchTrackLinks } from './api';
import type { AlbumRef, ArtistRef, Track } from './types';

export interface SongInfo {
  title: string;
  artists: ArtistRef[];
  album: AlbumRef | null;
  releaseDate: string | null;
  durationSec: number | null;
  views: string | null;
  likes: string | null;
  comments: string | null;
  videoId: string;
  plays: string | null;
  thumbnail: string | null;
}

function trimDotZero(value: number): string {
  return value >= 100 ? Math.round(value).toString() : value.toFixed(1).replace(/\.0$/, '');
}

/** Compact metric formatting for view and like counts (e.g. `1.4M`, `24K`). */
export function compactCount(value: number | null | undefined): string | null {
  if (value === null || value === undefined || !Number.isFinite(value) || value < 0) return null;
  if (value >= 1_000_000_000) return `${trimDotZero(value / 1_000_000_000)}B`;
  if (value >= 1_000_000) return `${trimDotZero(value / 1_000_000)}M`;
  if (value >= 1_000) return `${trimDotZero(value / 1_000)}K`;
  return Math.round(value).toLocaleString('en-US');
}

/** Extracts `"Released on: YYYY-MM-DD"` from auto-generated YouTube Art Track descriptions. */
export function extractReleasedOn(description: string | null | undefined): string | null {
  if (!description) return null;
  const match = description.match(/^Released on:\s*(\d{4}-\d{2}-\d{2})\b/im);
  return match?.[1] ?? null;
}

/** Extracts a 4-digit release year from album subtitle text such as `"Album • 2024"`. */
export function extractYearFromText(text: string | null | undefined): string | null {
  if (!text) return null;
  const match = text.match(/\b((?:19|20)\d{2})\b/);
  return match?.[1] ?? null;
}

/** Formats ISO `YYYY-MM-DD` strings cleanly in UTC; returns input unchanged otherwise. */
export function formatReleaseDate(raw: string | null | undefined): string | null {
  if (!raw) return null;
  const trimmed = raw.trim();
  if (!trimmed) return null;
  const iso = trimmed.match(/^(\d{4})-(\d{2})-(\d{2})$/);
  if (!iso) return trimmed;
  const year = Number(iso[1]);
  const month = Number(iso[2]);
  const day = Number(iso[3]);
  const date = new Date(Date.UTC(year, month - 1, day));
  if (Number.isNaN(date.getTime()) || date.getUTCMonth() !== month - 1 || date.getUTCDate() !== day) {
    return trimmed;
  }
  return new Intl.DateTimeFormat('en-US', {
    month: 'short',
    day: 'numeric',
    year: 'numeric',
    timeZone: 'UTC',
  }).format(date);
}

/** Strips trailing `"plays"` or `"views"` labels from YouTube display strings when using a fallback count. */
export function formatPlayCount(raw: string | null | undefined): string | null {
  if (!raw) return null;
  const cleaned = raw.replace(/\s+(?:plays|views)\s*$/i, '').trim();
  return cleaned || null;
}

function mergeAlbum(primary: AlbumRef | null, enriched: AlbumRef | null | undefined): AlbumRef | null {
  const id = primary?.id || enriched?.id || null;
  const name = primary?.name || enriched?.name || '';
  if (!id && !name) return null;
  return { name, id };
}

function mergeArtists(primary: readonly ArtistRef[], enriched: readonly ArtistRef[] | undefined, fallbackAuthor?: string | null, fallbackChannelId?: string | null): ArtistRef[] {
  const base = primary.filter((a) => a.name.trim());
  if (base.length > 0) {
    const byName = new Map((enriched ?? []).map((a) => [a.name.trim().toLowerCase(), a.id]));
    return base.map((a) => ({
      name: a.name,
      id: a.id ?? byName.get(a.name.trim().toLowerCase()) ?? null,
    }));
  }
  const fromLinks = (enriched ?? []).filter((a) => a.name.trim());
  if (fromLinks.length > 0) return fromLinks;
  const author = fallbackAuthor?.replace(/\s*-\s*Topic\s*$/i, '').trim();
  return author ? [{ name: author, id: fallbackChannelId ?? null }] : [];
}

/**
 * Fetches rich metadata and statistics for a track using YouTube InnerTube `getInfo`,
 * watch-queue link enrichment, and album release-year fallback.
 */
export async function fetchSongInfo(track: Track): Promise<SongInfo> {
  const isAddon = track.videoId.startsWith('src:');
  if (isAddon) {
    const validAlbumId = track.album?.id && !track.album.id.startsWith('src:') ? track.album.id : null;
    const albumPage = validAlbumId ? await fetchAlbum(validAlbumId).catch(() => null) : null;
    return {
      title: track.title,
      artists: [...track.artists],
      album: track.album,
      releaseDate: extractYearFromText(albumPage?.subtitle) ?? null,
      durationSec: track.durationSec,
      views: formatPlayCount(track.plays),
      likes: null,
      comments: null,
      videoId: track.videoId,
      plays: track.plays,
      thumbnail: track.thumbnail,
    };
  }

  const needsLinks = !track.album?.id || !track.album?.name || track.artists.every((a) => !a.id);
  const [linksResult, infoResult] = await Promise.allSettled([
    needsLinks ? fetchTrackLinks(track.videoId) : Promise.resolve(null),
    getMusicClient().then((yt) => yt.getInfo(track.videoId)),
  ]);

  const links = linksResult.status === 'fulfilled' ? linksResult.value : null;
  const info = infoResult.status === 'fulfilled' ? infoResult.value : null;

  if (!info && !links && infoResult.status === 'rejected') {
    throw infoResult.reason instanceof Error ? infoResult.reason : new Error('Failed to load song info');
  }

  const album = mergeAlbum(track.album, links?.album);
  const artists = mergeArtists(
    track.artists,
    links?.artists,
    info?.basic_info.author,
    info?.basic_info.channel_id,
  );

  const releasedOn = formatReleaseDate(extractReleasedOn(info?.basic_info.short_description));
  const published = info?.primary_info?.published?.toString()?.trim() || null;

  let albumYear: string | null = null;
  if (!releasedOn && album?.id && !album.id.startsWith('src:')) {
    const albumPage = await fetchAlbum(album.id).catch(() => null);
    albumYear = extractYearFromText(albumPage?.subtitle);
    if (!album.name && albumPage?.title) {
      album.name = albumPage.title;
    }
  }

  const viewNumber = info?.basic_info.view_count ?? info?.primary_info?.view_count?.original_view_count;
  const shortViews = formatPlayCount(info?.primary_info?.view_count?.short_view_count?.toString());
  const views = compactCount(viewNumber) ?? shortViews ?? formatPlayCount(track.plays);
  const likes = compactCount(info?.basic_info.like_count);
  const rawComments = info?.comments_entry_point_header?.comment_count?.toString()?.trim() || null;
  const comments = rawComments && rawComments !== '0' ? rawComments : rawComments === '0' ? '0' : null;
  const durationSec = track.durationSec ?? (info?.basic_info.duration || null);

  return {
    title: track.title || info?.basic_info.title || links?.title || '',
    artists,
    album,
    releaseDate: releasedOn ?? published ?? albumYear ?? null,
    durationSec,
    views,
    likes,
    comments,
    videoId: track.videoId,
    plays: track.plays,
    thumbnail: track.thumbnail || links?.thumbnail || info?.basic_info.thumbnail?.[0]?.url || null,
  };
}
