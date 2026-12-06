import { ArrowUpRight, BarChart3, ListMusic, Pin, Settings } from 'lucide-react';
import { useEffect, useState, type MouseEvent } from 'react';
import { MdOutlineExtension } from 'react-icons/md';
import { useLocation, useNavigate } from 'react-router';
import { PrefetchLink, PrefetchNavLink } from '@/components/PrefetchLink';
import { LogoMark } from '@/components/icons/LogoMark';
import {
  AlbumsIcon,
  AllPlaylistsIcon,
  ArtistsIcon,
  HomeIcon,
  MadeForYouIcon,
  NewIcon,
  RecentlyAddedIcon,
  SearchIcon,
  SongsIcon,
  type NavIconProps,
} from '@/components/icons/NavIcons';
import { hrefFor } from '@/components/music/links';
import { isQueueSourceCurrent } from '@/components/music/nowPlayingMatch';
import { PlayingIndicator } from '@/components/music/PlayingIndicator';
import { config } from '@/config';
import { desktop } from '@/desktop';
import { LIBRARY_SECTIONS, type LibrarySection } from '@/data/music/library';
import { useLibraryPlaylists, useSignedIn } from '@/data/music/queries';
import { useSpotifyPlaylists } from '@/data/spotify/queries';
import { useExtensionUpdate } from '@/extension/useExtensionUpdate';
import { useSpotifySignedIn } from '@/extension/useSpotifyAuth';
import { usePinnedPlaylists } from '@/state/pinnedPlaylists';
import { usePlayer } from '@/state/player';
import { useUi } from '@/state/ui';
import { AccountButton } from './AccountButton';
import {
  getLastNonSettingsHref,
  getLastSearchHref,
  isSettingsPath,
  scrollPageToTop,
} from './navigationMemory';

interface NavItem {
  to: string;
  label: string;
  Icon: (props: NavIconProps) => React.ReactNode;
}

const PRIMARY: NavItem[] = [
  { to: '/search', label: 'Search', Icon: SearchIcon },
  { to: '/home', label: 'Home', Icon: HomeIcon },
  { to: '/new', label: 'New', Icon: NewIcon },
  ...(config.desktop ? [{ to: '/replay', label: 'Replay', Icon: (props: NavIconProps) => <BarChart3 {...props} /> }] : []),
];

const LIBRARY_ICONS: Record<Exclude<LibrarySection, 'playlists'>, NavItem['Icon']> = {
  recent: RecentlyAddedIcon,
  artists: ArtistsIcon,
  albums: AlbumsIcon,
  songs: SongsIcon,
  'made-for-you': MadeForYouIcon,
};

const LIBRARY: NavItem[] = (Object.keys(LIBRARY_ICONS) as (keyof typeof LIBRARY_ICONS)[]).map((section) => ({
  to: `/library/${section}`,
  label: LIBRARY_SECTIONS[section].title,
  Icon: LIBRARY_ICONS[section],
}));

// A sidebar row; NavLink sets aria-current on the page's own row.
const item =
  'group flex h-9 items-center gap-2.5 mb-0.5 px-2.5 py-1 rounded-[11px] type-body-reduced text-primary transition-[background-color] duration-150 hover:bg-quinary aria-[current=page]:bg-[color-mix(in_srgb,var(--systemPrimary)_10%,transparent)]';
// Apple's glyphs, drawn at 24px (their 24-unit box), which the user preferred to Apple's own 28px.
const icon =
  'inline-grid size-6 flex-none place-items-center transition-colors duration-200 [color:var(--artist-icon,var(--systemPrimary))] group-aria-[current=page]:[color:var(--artist-icon,var(--keyColor))]';
const navLabel = 'min-w-0 truncate';
// "Library", "Playlists" (report §1: 12px/15px 600, secondary, padding 4px 8px).
const sectionHeader = 'mt-4 px-2 py-1 type-callout-emphasized text-secondary';
const list = 'flex flex-col';

function SectionNavLink({
  to,
  end,
  className,
  onNavigate,
  children,
}: {
  to: string;
  end?: boolean;
  className: string;
  onNavigate: () => void;
  children: React.ReactNode;
}) {
  const location = useLocation();
  const target = to === '/search' && location.pathname !== '/search' ? getLastSearchHref() : to;
  const targetPath = target.split(/[?#]/)[0] ?? target;
  const sameHref = `${location.pathname}${location.search}` === target;

  return (
    <PrefetchNavLink
      to={target}
      end={end}
      state={{ restoreScroll: true }}
      className={className}
      onClick={(e: MouseEvent<HTMLAnchorElement>) => {
        if (sameHref) {
          e.preventDefault();
          scrollPageToTop();
          if (targetPath === '/search') {
            document.querySelector<HTMLInputElement>('main input[type="search"]')?.focus();
          }
        }
        onNavigate();
      }}
    >
      {children}
    </PrefetchNavLink>
  );
}

function NavList({ items, onNavigate }: { items: NavItem[]; onNavigate: () => void }) {
  return (
    <ul className={list}>
      {items.map(({ to, label, Icon }) => (
        <li key={to}>
          <SectionNavLink to={to} className={item} onNavigate={onNavigate}>
            <Icon size={24} className={icon} />
            <span className={navLabel}>{label}</span>
          </SectionNavLink>
        </li>
      ))}
    </ul>
  );
}

/** Library and Playlists (report §1), once YouTube requests are made as the user. */
function LibraryNav({ onNavigate }: { onNavigate: () => void }) {
  const playlists = useLibraryPlaylists();
  const pinned = usePinnedPlaylists((s) => s.pinned);
  const togglePin = usePinnedPlaylists((s) => s.togglePin);
  const activeSource = usePlayer((s) => (s.nowPlaying ? (s.queue[s.index]?.source ?? null) : null));
  const playing = usePlayer((s) => s.status === 'playing' || s.status === 'buffering');
  const pinnedOrder = new Map(pinned.map((p, idx) => [p.id, idx]));
  const sortedPlaylists = playlists.data
    ? [...playlists.data].sort((a, b) => {
        const ai = pinnedOrder.get(a.id);
        const bi = pinnedOrder.get(b.id);
        if (ai !== undefined && bi !== undefined) return ai - bi;
        if (ai !== undefined) return -1;
        if (bi !== undefined) return 1;
        return 0;
      })
    : undefined;
  return (
    <>
      <h2 className={sectionHeader}>Library</h2>
      <NavList items={LIBRARY} onNavigate={onNavigate} />
      <h2 className={sectionHeader}>Playlists</h2>
      <ul className={list}>
        <li>
          <SectionNavLink to="/library/playlists" className={item} onNavigate={onNavigate}>
            <AllPlaylistsIcon size={24} className={icon} />
            <span className={navLabel}>{LIBRARY_SECTIONS.playlists.title}</span>
          </SectionNavLink>
        </li>
        {sortedPlaylists?.map((playlist) => {
          const isCurrent = isQueueSourceCurrent(activeSource, 'playlist', playlist.id);
          const isPinned = pinnedOrder.has(playlist.id);
          return (
            <li key={playlist.id} className="group/row relative flex items-center">
              <SectionNavLink to={hrefFor(playlist) ?? '/library/playlists'} className={`${item} min-w-0 flex-1 pr-7`} onNavigate={onNavigate}>
                <span className={icon}>
                  <ListMusic size={17} strokeWidth={1.8} />
                </span>
                <span className={navLabel}>{playlist.title}</span>
                {isCurrent && (
                  <PlayingIndicator
                    playing={playing}
                    plate={false}
                    className="ml-auto shrink-0 [color:var(--artist-icon,var(--keyColor))]"
                  />
                )}
              </SectionNavLink>
              <button
                type="button"
                aria-label={isPinned ? `Unpin ${playlist.title}` : `Pin ${playlist.title} to top`}
                title={isPinned ? 'Unpin playlist' : 'Pin to top & Home'}
                onClick={() =>
                  togglePin({
                    id: playlist.id,
                    title: playlist.title,
                    subtitle: playlist.subtitle || 'Playlist',
                    thumbnail: playlist.thumbnail,
                    kind: 'playlist',
                  })
                }
                className={`absolute right-1.5 grid size-6 place-items-center rounded-[6px] transition-[opacity,color,background-color] duration-100 hover:bg-quaternary ${
                  isPinned
                    ? 'text-key opacity-100'
                    : 'text-secondary opacity-0 group-hover/row:opacity-100 focus-visible:opacity-100 hover:text-primary'
                }`}
              >
                <Pin size={13} strokeWidth={2.1} fill={isPinned ? 'currentColor' : 'none'} />
              </button>
            </li>
          );
        })}
      </ul>
    </>
  );
}

/** Spotify's playlists, once the extension can read them as the user (prompt §7.1). */
function SpotifyNav({ onNavigate }: { onNavigate: () => void }) {
  const playlists = useSpotifyPlaylists();
  const pinned = usePinnedPlaylists((s) => s.pinned);
  const togglePin = usePinnedPlaylists((s) => s.togglePin);
  const activeSource = usePlayer((s) => (s.nowPlaying ? (s.queue[s.index]?.source ?? null) : null));
  const playing = usePlayer((s) => s.status === 'playing' || s.status === 'buffering');
  const pinnedOrder = new Map(pinned.map((p, idx) => [p.id, idx]));
  const sortedPlaylists = playlists.data
    ? [...playlists.data].sort((a, b) => {
        const ai = pinnedOrder.get(a.id);
        const bi = pinnedOrder.get(b.id);
        if (ai !== undefined && bi !== undefined) return ai - bi;
        if (ai !== undefined) return -1;
        if (bi !== undefined) return 1;
        return 0;
      })
    : undefined;
  return (
    <>
      <h2 className={sectionHeader}>Spotify</h2>
      <ul className={list}>
        <li>
          <SectionNavLink to="/spotify" end className={item} onNavigate={onNavigate}>
            <AllPlaylistsIcon size={24} className={icon} />
            <span className={navLabel}>All Spotify Playlists</span>
          </SectionNavLink>
        </li>
        {sortedPlaylists?.map((playlist) => {
          const isCurrent = isQueueSourceCurrent(activeSource, 'spotify-playlist', playlist.id);
          const isPinned = pinnedOrder.has(playlist.id);
          return (
            <li key={playlist.id} className="group/row relative flex items-center">
              <SectionNavLink to={`/spotify/playlist/${encodeURIComponent(playlist.id)}`} className={`${item} min-w-0 flex-1 pr-7`} onNavigate={onNavigate}>
                <span className={icon}>
                  <ListMusic size={17} strokeWidth={1.8} />
                </span>
                <span className={navLabel}>{playlist.name}</span>
                {isCurrent && (
                  <PlayingIndicator
                    playing={playing}
                    plate={false}
                    className="ml-auto shrink-0 [color:var(--artist-icon,var(--keyColor))]"
                  />
                )}
              </SectionNavLink>
              <button
                type="button"
                aria-label={isPinned ? `Unpin ${playlist.name}` : `Pin ${playlist.name} to top`}
                title={isPinned ? 'Unpin playlist' : 'Pin to top & Home'}
                onClick={() =>
                  togglePin({
                    id: playlist.id,
                    title: playlist.name,
                    subtitle: 'Spotify Playlist',
                    thumbnail: playlist.imageUrl,
                    kind: 'spotify-playlist',
                  })
                }
                className={`absolute right-1.5 grid size-6 place-items-center rounded-[6px] transition-[opacity,color,background-color] duration-100 hover:bg-quaternary ${
                  isPinned
                    ? 'text-key opacity-100'
                    : 'text-secondary opacity-0 group-hover/row:opacity-100 focus-visible:opacity-100 hover:text-primary'
                }`}
              >
                <Pin size={13} strokeWidth={2.1} fill={isPinned ? 'currentColor' : 'none'} />
              </button>
            </li>
          );
        })}
      </ul>
    </>
  );
}

/** The left glass sidebar (report §1). */
export function Sidebar() {
  const location = useLocation();
  const navigate = useNavigate();
  const drawerOpen = useUi((s) => s.drawerOpen);
  const setDrawerOpen = useUi((s) => s.setDrawerOpen);
  const update = useExtensionUpdate();
  const signedIn = useSignedIn();
  const spotifySignedIn = useSpotifySignedIn();
  const close = () => setDrawerOpen(false);
  const inSettings = isSettingsPath(location.pathname);
  const isMac = desktop?.platform === 'darwin';
  const [isMacFullscreen, setIsMacFullscreen] = useState(false);

  useEffect(() => {
    if (!isMac || !desktop?.window) return;
    let alive = true;
    void desktop.window
      .state()
      .then((st) => {
        if (alive) setIsMacFullscreen(st.fullscreen);
      })
      .catch(() => {});
    const unsub = desktop.window.onStateChange?.((st) => {
      if (alive) setIsMacFullscreen(st.fullscreen);
    });
    return () => {
      alive = false;
      unsub?.();
    };
  }, [isMac]);

  return (
    <>
      {/* Below 484px the sidebar is a drawer opened from the top bar's menu button. */}
      <nav
        className="glass-pill absolute inset-y-3.5 left-3.5 z-(--z-web-chrome) flex w-[calc(var(--web-navigation-width)-26px)] flex-col overflow-hidden rounded-[24px] [contain:layout_style] max-sm:inset-y-3 max-sm:left-3 max-sm:w-[min(280px,calc(100vw-24px))] max-sm:-translate-x-[calc(100%+24px)] max-sm:transition-transform max-sm:duration-(--duration-panel) max-sm:ease-panel max-sm:will-change-transform max-sm:data-[open=true]:translate-none"
        data-open={drawerOpen}
        aria-label="Main"
      >
        <div className={`relative z-1 flex h-15 items-center px-4.5 ${isMac && !isMacFullscreen ? 'mt-7 max-sm:mt-1' : 'mt-1'}`}>
          <PrefetchLink
            to="/home"
            state={{ restoreScroll: true }}
            className="inline-flex items-center gap-2 rounded-[6px]"
            aria-label="BitChord, Home"
            onClick={(e) => {
              if (location.pathname === '/home') {
                e.preventDefault();
                scrollPageToTop();
              }
              close();
            }}
          >
            {/* White on dark, as Apple's own wordmark; tints to the artist's colour on artist pages while leaving the text primary. */}
            <LogoMark size={22} className="transition-colors duration-200 [color:var(--artist-icon,var(--systemPrimary))]" />
            <span className="type-[700_19px/24px] tracking-[-0.01em]">BitChord</span>
          </PrefetchLink>
        </div>
        <div className="relative z-1 min-h-0 flex-1 overflow-y-auto overscroll-contain px-3 py-1 [mask-image:linear-gradient(180deg,transparent_0%,#000_10px,#000_calc(100%-12px),transparent_100%)] [scrollbar-width:none]">
          <NavList items={PRIMARY} onNavigate={close} />
          {signedIn && <LibraryNav onNavigate={close} />}
          {spotifySignedIn && <SpotifyNav onNavigate={close} />}
        </div>
        <div className="relative z-1 flex flex-col gap-2 px-3 pt-2.5 pb-4">
          {!config.desktop && (
            <SectionNavLink to="/extension" className={item} onNavigate={close}>
              {/* Chrome's own toolbar glyph for extensions (Material "extension"). */}
              <span className={icon}>
                <MdOutlineExtension size={18} />
              </span>
              <span className={navLabel}>BitChord Extension</span>
              {update.state === 'available' && (
                <span className="ml-auto rounded-[10px] bg-key px-[7px] py-0.5 type-subhead-emphasized text-white" title={`Version ${update.latest.version} is available`}>
                  Update
                </span>
              )}
            </SectionNavLink>
          )}
          {!config.desktop && <AccountButton />}
          <div className="flex items-center justify-between gap-2">
            {config.desktop ? (
              <div className="min-w-0 flex-1">
                <AccountButton />
              </div>
            ) : (
              <a className="inline-flex items-center gap-1 ps-1 type-callout text-primary hover:underline" href={config.androidAppUrl} target="_blank" rel="noreferrer">
                <span>Get the Android app</span>
                <ArrowUpRight size={14} strokeWidth={2} className="transition-colors duration-200 [color:var(--artist-icon,currentColor)]" />
              </a>
            )}
            <PrefetchNavLink
              to="/settings"
              className="grid size-7 flex-none place-items-center rounded-nav text-secondary hover:bg-quinary hover:text-primary aria-[current=page]:bg-quinary aria-[current=page]:text-primary"
              aria-label={inSettings ? 'Close Settings' : 'Settings'}
              title={inSettings ? 'Back to previous page' : 'Settings'}
              onClick={(e) => {
                if (inSettings) {
                  e.preventDefault();
                  navigate(getLastNonSettingsHref(), { state: { restoreScroll: true } });
                }
                close();
              }}
            >
              <Settings size={17} strokeWidth={1.9} className="transition-colors duration-200 [color:var(--artist-icon,currentColor)]" />
            </PrefetchNavLink>
          </div>
        </div>
      </nav>
      {drawerOpen && <div className="absolute inset-0 z-[calc(var(--z-web-chrome)-1)] hidden bg-scrim max-sm:block" onClick={close} aria-hidden="true" />}
    </>
  );
}
