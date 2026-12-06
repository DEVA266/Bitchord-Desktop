import { useQuery } from '@tanstack/react-query';
import { Check, Copy, Disc3, ExternalLink, X } from 'lucide-react';
import { useCallback, useEffect, useId, useState } from 'react';
import { createPortal } from 'react-dom';
import { useNavigate } from 'react-router';
import { fetchSongInfo, formatPlayCount, type SongInfo } from '@/data/music/songInfo';
import type { ArtistRef, Track } from '@/data/music/types';
import { artistCredits } from '@/lib/artistCredits';
import { sizedArtwork } from '@/lib/artwork';
import { useUi } from '@/state/ui';
import { formatDuration } from './links';
import { resolveAlbumRoute, resolveArtistRoute } from './trackActions';

function InfoRow({
  label,
  value,
  loading = false,
  mono = false,
  action,
}: {
  label: string;
  value: string | null | undefined;
  loading?: boolean;
  mono?: boolean;
  action?: { label: string; onClick: () => void } | null;
}) {
  return (
    <div className="flex items-center justify-between gap-4 border-b border-divider/70 py-2.5 last:border-b-0">
      <span className="shrink-0 type-callout text-secondary">{label}</span>
      {loading && !value ? (
        <span className="h-3.5 w-24 animate-pulse rounded bg-quinary" />
      ) : action && value ? (
        <button
          type="button"
          className="inline-flex min-w-0 items-center gap-1.5 text-right type-body text-primary transition-colors hover:text-key"
          onClick={action.onClick}
          title={action.label}
        >
          <span className="truncate">{value}</span>
          <ExternalLink size={12} className="shrink-0 opacity-65" />
        </button>
      ) : (
        <span
          className={`min-w-0 truncate text-right type-body ${value ? 'text-primary' : 'text-tertiary'} ${
            mono ? 'font-mono text-[12px]' : ''
          }`}
        >
          {value || '—'}
        </span>
      )}
    </div>
  );
}

/**
 * Modal displaying full track metadata and YouTube statistics, opened from
 * `TrackMenu` (`Song Info`) anywhere in the app.
 */
export function SongInfoDialog() {
  const track = useUi((s) => s.songInfoTrack);
  const setSongInfoTrack = useUi((s) => s.setSongInfoTrack);
  const pushModalDepth = useUi((s) => s.pushModalDepth);
  const popModalDepth = useUi((s) => s.popModalDepth);

  if (!track) return null;

  return (
    <SongInfoSheet
      key={track.videoId}
      track={track}
      onClose={() => setSongInfoTrack(null)}
      pushModalDepth={pushModalDepth}
      popModalDepth={popModalDepth}
    />
  );
}

function SongInfoSheet({
  track,
  onClose,
  pushModalDepth,
  popModalDepth,
}: {
  track: Track;
  onClose: () => void;
  pushModalDepth: () => void;
  popModalDepth: () => void;
}) {
  const titleId = useId();
  const navigate = useNavigate();
  const [copiedId, setCopiedId] = useState(false);

  useEffect(() => {
    pushModalDepth();
    return () => popModalDepth();
  }, [pushModalDepth, popModalDepth]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') onClose();
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [onClose]);

  const { data, isLoading, isError, refetch } = useQuery<SongInfo>({
    queryKey: ['song-info', track.videoId],
    queryFn: () => fetchSongInfo(track),
    staleTime: 5 * 60_000,
    retry: 1,
  });

  const info: SongInfo = data ?? {
    title: track.title,
    artists: track.artists,
    album: track.album,
    releaseDate: null,
    durationSec: track.durationSec,
    views: formatPlayCount(track.plays),
    likes: null,
    comments: null,
    videoId: track.videoId,
    plays: track.plays,
    thumbnail: track.thumbnail,
  };

  const artUrl = info.thumbnail ? sizedArtwork(info.thumbnail, 180) : null;
  const artistLine = info.artists.map((a) => a.name).filter(Boolean).join(', ');
  const credits = artistCredits(artistLine, info.artists);
  const durationLabel = info.durationSec ? formatDuration(info.durationSec) : null;

  const openHref = useCallback(
    (to: string) => {
      onClose();
      useUi.getState().setFullScreen(false);
      navigate(to);
    },
    [navigate, onClose],
  );

  const handleOpenAlbum = useCallback(() => {
    const targetTrack: Track = { ...track, album: info.album, artists: info.artists };
    void resolveAlbumRoute(targetTrack).then(openHref);
  }, [info.album, info.artists, openHref, track]);

  const handleOpenArtist = useCallback(
    (credit: ArtistRef | null) => {
      const targetTrack: Track = { ...track, album: info.album, artists: info.artists };
      void resolveArtistRoute(targetTrack, credit).then(openHref);
    },
    [info.album, info.artists, openHref, track],
  );

  const handleCopyId = useCallback(() => {
    if (!navigator.clipboard?.writeText) return;
    void navigator.clipboard.writeText(info.videoId).then(() => {
      setCopiedId(true);
      window.setTimeout(() => setCopiedId(false), 1600);
    });
  }, [info.videoId]);

  return createPortal(
    <div
      className="fixed inset-0 z-(--z-modal) grid animate-fade place-items-center bg-scrim p-4"
      onPointerDown={(e) => e.target === e.currentTarget && onClose()}
    >
      <div
        className="flex w-[min(460px,calc(100vw-32px))] animate-zoom flex-col overflow-hidden rounded-[16px] border border-white/15 bg-page shadow-glass"
        role="dialog"
        aria-modal="true"
        aria-labelledby={titleId}
      >
        <div className="flex items-center justify-between border-b border-divider/80 px-5 py-3.5">
          <h2 id={titleId} className="type-title-2-emphasized text-primary">
            Song Info
          </h2>
          <button
            type="button"
            className="grid size-7 place-items-center rounded-full bg-quinary text-secondary transition-colors hover:bg-quaternary hover:text-primary"
            onClick={onClose}
            aria-label="Close"
          >
            <X size={15} />
          </button>
        </div>

        <div className="flex flex-col gap-4 px-5 py-4">
          <div className="flex items-center gap-3.5">
            {artUrl ? (
              <img
                src={artUrl}
                alt={info.title}
                className="size-16 shrink-0 rounded-[8px] object-cover shadow-sm"
              />
            ) : (
              <div className="grid size-16 shrink-0 place-items-center rounded-[8px] bg-quinary text-secondary">
                <Disc3 size={24} />
              </div>
            )}
            <div className="min-w-0 flex-1">
              <p className="line-clamp-2 type-title-3-emphasized text-primary">{info.title}</p>
              {artistLine && (
                <p className="mt-0.5 truncate type-body text-secondary">{artistLine}</p>
              )}
              {info.album?.name && (
                <p className="mt-0.5 truncate type-callout text-tertiary">{info.album.name}</p>
              )}
            </div>
          </div>

          {isError && (
            <div className="flex items-center justify-between gap-3 rounded-[10px] bg-quinary px-3.5 py-2.5">
              <span className="type-callout text-secondary">
                Could not fetch live YouTube stats.
              </span>
              <button
                type="button"
                className="shrink-0 rounded-[8px] bg-quaternary px-2.5 py-1 type-callout-emphasized text-primary hover:opacity-85"
                onClick={() => void refetch()}
              >
                Retry
              </button>
            </div>
          )}

          <div className="rounded-[12px] bg-quinary/70 px-3.5 py-0.5">
            <InfoRow
              label="Album"
              value={info.album?.name ?? null}
              loading={isLoading}
              action={info.album?.name || info.album?.id ? { label: 'Open album', onClick: handleOpenAlbum } : null}
            />
            <div className="flex items-center justify-between gap-4 border-b border-divider/70 py-2.5">
              <span className="shrink-0 type-callout text-secondary">
                {credits.length > 1 ? 'Artists' : 'Artist'}
              </span>
              {credits.length > 0 ? (
                <div className="flex min-w-0 flex-wrap justify-end gap-x-1.5 gap-y-1">
                  {credits.map((credit, idx) => (
                    <span key={`${credit.id ?? ''}:${credit.name}`} className="inline-flex items-center">
                      <button
                        type="button"
                        className="truncate type-body text-primary transition-colors hover:text-key"
                        onClick={() => handleOpenArtist(credit)}
                      >
                        {credit.name}
                      </button>
                      {idx < credits.length - 1 && <span className="text-tertiary">,</span>}
                    </span>
                  ))}
                </div>
              ) : (
                <span className="type-body text-tertiary">—</span>
              )}
            </div>
            <InfoRow label="Release date" value={info.releaseDate} loading={isLoading} />
            <InfoRow label="Duration" value={durationLabel} loading={isLoading} />
            <InfoRow label="Views" value={info.views} loading={isLoading} />
            <InfoRow label="Likes" value={info.likes} loading={isLoading} />
            <InfoRow label="Comments" value={info.comments} loading={isLoading} />
            <div className="flex items-center justify-between gap-4 py-2.5">
              <span className="shrink-0 type-callout text-secondary">Track ID</span>
              <button
                type="button"
                className="inline-flex min-w-0 items-center gap-1.5 font-mono text-[12px] text-secondary transition-colors hover:text-primary"
                onClick={handleCopyId}
                title="Copy track ID"
              >
                <span className="truncate">{info.videoId}</span>
                {copiedId ? (
                  <Check size={12} className="shrink-0 text-green-500" />
                ) : (
                  <Copy size={12} className="shrink-0 opacity-65" />
                )}
              </button>
            </div>
          </div>
        </div>

        <div className="flex justify-end border-t border-divider/80 px-5 py-3">
          <button
            type="button"
            className="rounded-[12px] bg-key px-4 py-1.5 type-callout-emphasized text-white transition-opacity hover:opacity-90"
            onClick={onClose}
            autoFocus
          >
            Done
          </button>
        </div>
      </div>
    </div>,
    document.body,
  );
}
