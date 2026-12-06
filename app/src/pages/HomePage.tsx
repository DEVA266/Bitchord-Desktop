import { ArrowDown, ArrowUp, ArrowUpDown, RotateCcw } from 'lucide-react';
import { Fragment, useEffect, useRef, useState } from 'react';
import { PageHeader } from '@/components/PageHeader';
import { Shelves, ShelfView, TrackShelf } from '@/components/music/ShelfView';
import { LoadError, LoadMoreError, NeedsExtension } from '@/components/music/States';
import { config } from '@/config';
import { desktop } from '@/desktop';
import { useHome, useLibrary, useYouTubeReady } from '@/data/music/queries';
import { useYtAuth } from '@/extension/useYtAuth';
import type { Track } from '@/data/music/types';
import { HomeSkeleton } from '@/skeletons/PageSkeletons';
import { ShelfSkeleton } from '@/skeletons/ShelfSkeleton';
import {
  pinnedToMusicItem,
  useHomeLayout,
  usePinnedPlaylists,
  type HomeSectionKey,
} from '@/state/pinnedPlaylists';

const RECENT_TITLE = 'Recently Played';
const RECENT_LIMIT = 20;
const RECENT_SOURCE = { title: RECENT_TITLE, type: 'home' as const };

const SECTION_LABELS: Record<HomeSectionKey, string> = {
  recent: 'Recently Played',
  pinned: 'Pinned Playlists',
  feed: 'Recommended & Feed',
};

/**
 * The account's listening history, newest first, one row per song
 * (YtMusicRepository.recentlyPlayed): the first 20, signed in only. The same
 * query as Library's Recently Played, so either page warms the other.
 */
function useRecentlyPlayed(): Track[] {
  const history = useLibrary('recent');
  const first = history.data?.pages[0]?.data.tracks ?? [];
  const seen = new Set<string>();
  return first.filter((t) => !seen.has(t.videoId) && seen.add(t.videoId)).slice(0, RECENT_LIMIT);
}

/** YouTube Music's home feed, as Apple's Home: shelf after shelf, more as you scroll. */
export default function HomePage() {
  const { missing } = useYouTubeReady();
  const ytAuth = useYtAuth();
  const home = useHome();
  const recent = useRecentlyPlayed();
  const pinned = usePinnedPlaylists((s) => s.pinned);
  const movePin = usePinnedPlaylists((s) => s.movePin);
  const { order, moveSection, resetOrder } = useHomeLayout();
  const [arranging, setArranging] = useState(false);
  const sentinel = useRef<HTMLDivElement>(null);
  const showDesktopSignIn =
    config.desktop && desktop?.yt && ytAuth.state === 'ready' && !ytAuth.auth.signedIn;

  // Loads the next shelves before the bottom comes into view; after a failed
  // page it waits for Try Again rather than retrying on every scroll.
  useEffect(() => {
    const el = sentinel.current;
    if (!el || !home.hasNextPage || home.isFetchNextPageError) return;
    const observer = new IntersectionObserver(
      ([entry]) => {
        if (entry?.isIntersecting && !home.isFetchingNextPage) void home.fetchNextPage();
      },
      { root: document.getElementById('scrollable-page'), rootMargin: '600px' },
    );
    observer.observe(el);
    return () => observer.disconnect();
  }, [home.hasNextPage, home.isFetchingNextPage, home.isFetchNextPageError, home.fetchNextPage]);

  const arrangeButton = (
    <button
      type="button"
      onClick={() => setArranging((v) => !v)}
      aria-pressed={arranging}
      className={`inline-flex h-8 items-center gap-1.5 rounded-pill px-3 type-callout-emphasized transition-colors ${
        arranging ? 'bg-key-bg text-white' : 'bg-quinary text-secondary hover:bg-quaternary hover:text-primary'
      }`}
    >
      <ArrowUpDown size={14} strokeWidth={2.2} />
      <span>{arranging ? 'Done' : 'Arrange'}</span>
    </button>
  );

  if (missing) {
    return (
      <>
        <PageHeader title="Home" />
        <NeedsExtension />
      </>
    );
  }
  // Only a failed first page replaces the feed; a later one is shown under it.
  if (home.isError && !home.data) {
    return (
      <>
        <PageHeader title="Home" />
        <LoadError error={home.error} onRetry={() => void home.refetch()} />
      </>
    );
  }
  if (!home.data) return <HomeSkeleton />;

  // YouTube's feed can carry its own, older Recently Played; the history wins, as on the phone.
  const shelves = home.data.pages
    .flatMap((page) => page.data)
    .filter((shelf) => !(recent.length > 0 && shelf.title.trim().toLowerCase() === RECENT_TITLE.toLowerCase()));

  const renderSection = (key: HomeSectionKey) => {
    if (key === 'recent') {
      return recent.length > 0 ? (
        <TrackShelf title={RECENT_TITLE} to="/library/recent" tracks={recent} source={RECENT_SOURCE} />
      ) : null;
    }
    if (key === 'pinned') {
      return pinned.length > 0 ? (
        <ShelfView
          shelf={{
            title: 'Pinned Playlists',
            strapline: null,
            layout: 'square',
            items: pinned.map(pinnedToMusicItem),
            seeAll: null,
          }}
        />
      ) : null;
    }
    return <Shelves shelves={shelves} />;
  };

  return (
    <>
      <PageHeader title="Home" actions={arrangeButton} />
      {arranging && (
        <div className="mx-(--body-gutter) mt-4 grid gap-4 rounded-[14px] bg-quinary p-4 ring-1 ring-white/10 md:grid-cols-2">
          <div>
            <div className="mb-2 flex items-center justify-between">
              <span className="type-callout-emphasized text-primary">Home Section Order</span>
              <button
                type="button"
                onClick={resetOrder}
                className="inline-flex items-center gap-1 type-footnote text-secondary hover:text-primary"
              >
                <RotateCcw size={12} />
                <span>Reset</span>
              </button>
            </div>
            <ul className="flex flex-col gap-1.5">
              {order.map((key, idx) => (
                <li
                  key={key}
                  className="flex items-center justify-between rounded-[8px] bg-page/60 px-3 py-1.5 type-callout text-primary"
                >
                  <span>
                    {idx + 1}. {SECTION_LABELS[key]}
                  </span>
                  <div className="flex items-center gap-1">
                    <button
                      type="button"
                      disabled={idx === 0}
                      aria-label={`Move ${SECTION_LABELS[key]} up`}
                      onClick={() => moveSection(key, -1)}
                      className="grid size-6 place-items-center rounded-[6px] text-secondary hover:bg-quaternary hover:text-primary disabled:opacity-30"
                    >
                      <ArrowUp size={14} />
                    </button>
                    <button
                      type="button"
                      disabled={idx === order.length - 1}
                      aria-label={`Move ${SECTION_LABELS[key]} down`}
                      onClick={() => moveSection(key, 1)}
                      className="grid size-6 place-items-center rounded-[6px] text-secondary hover:bg-quaternary hover:text-primary disabled:opacity-30"
                    >
                      <ArrowDown size={14} />
                    </button>
                  </div>
                </li>
              ))}
            </ul>
          </div>
          {pinned.length > 1 && (
            <div>
              <div className="mb-2 type-callout-emphasized text-primary">Pinned Playlists Order</div>
              <ul className="flex flex-col gap-1.5">
                {pinned.map((p, idx) => (
                  <li
                    key={p.id}
                    className="flex items-center justify-between gap-2 rounded-[8px] bg-page/60 px-3 py-1.5 type-callout text-primary"
                  >
                    <span className="truncate">
                      {idx + 1}. {p.title}
                    </span>
                    <div className="flex shrink-0 items-center gap-1">
                      <button
                        type="button"
                        disabled={idx === 0}
                        aria-label={`Move ${p.title} earlier`}
                        onClick={() => movePin(p.id, -1)}
                        className="grid size-6 place-items-center rounded-[6px] text-secondary hover:bg-quaternary hover:text-primary disabled:opacity-30"
                      >
                        <ArrowUp size={14} />
                      </button>
                      <button
                        type="button"
                        disabled={idx === pinned.length - 1}
                        aria-label={`Move ${p.title} later`}
                        onClick={() => movePin(p.id, 1)}
                        className="grid size-6 place-items-center rounded-[6px] text-secondary hover:bg-quaternary hover:text-primary disabled:opacity-30"
                      >
                        <ArrowDown size={14} />
                      </button>
                    </div>
                  </li>
                ))}
              </ul>
            </div>
          )}
        </div>
      )}
      {showDesktopSignIn && (
        <div className="mx-(--body-gutter) mt-4 mb-2 flex flex-wrap items-center justify-between gap-3 rounded-[16px] bg-quinary px-4 py-3 ring-1 ring-white/10">
          <div className="min-w-0">
            <div className="type-title-3 text-primary">Sign in with Google</div>
            <div className="type-callout text-secondary">
              Sync your YouTube Music Home feed, playlists, and listening stats with your Android device.
            </div>
          </div>
          <button
            type="button"
            onClick={() => void desktop?.yt?.openSignIn(false)}
            className="inline-flex h-9 items-center gap-2 rounded-pill bg-white px-4 type-[600_13px/18px] text-black shadow-xs transition-[filter] hover:brightness-95"
          >
            <span>Continue with Google</span>
          </button>
        </div>
      )}
      {order.map((key) => (
        <Fragment key={key}>{renderSection(key)}</Fragment>
      ))}
      <div ref={sentinel} />
      {home.isFetchingNextPage && <ShelfSkeleton kind="square" />}
      {home.isFetchNextPageError && <LoadMoreError onRetry={() => void home.fetchNextPage()} />}
    </>
  );
}
