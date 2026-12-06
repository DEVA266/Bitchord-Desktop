import { useEffect, useState } from 'react';
import { BarChart3, Clock, Cloud, Disc3, Laptop, Play, RefreshCw, Smartphone, Users } from 'lucide-react';
import { PageHeader } from '@/components/PageHeader';
import { PrefetchLink } from '@/components/PrefetchLink';
import { artworkAtPixels } from '@/lib/artwork';
import { config } from '@/config';
import { desktop } from '@/desktop';
import { usePlayer } from '@/state/player';
import { settingsUi } from './settingsStyles';

type PeriodKey = 'THIS_WEEK' | 'THIS_MONTH' | 'THIS_YEAR' | 'ALL_TIME';

const PERIODS: Array<{ key: PeriodKey; label: string }> = [
  { key: 'THIS_WEEK', label: 'This week' },
  { key: 'THIS_MONTH', label: 'This month' },
  { key: 'THIS_YEAR', label: 'This year' },
  { key: 'ALL_TIME', label: 'All time' },
];

type ReplaySummaryData = Awaited<ReturnType<NonNullable<NonNullable<typeof desktop>['replay']>['summary']>>;

function formatDurationMs(ms: number): string {
  const totalMin = Math.round(ms / 60_000);
  if (totalMin < 60) return `${totalMin} min`;
  const hours = Math.floor(totalMin / 60);
  const mins = totalMin % 60;
  return mins > 0 ? `${hours} hr ${mins} min` : `${hours} hr`;
}

function formatHour(hour: number | null | undefined): string {
  if (hour === null || hour === undefined) return '—';
  const h12 = hour % 12 || 12;
  const suffix = hour >= 12 ? 'PM' : 'AM';
  return `${h12}:00 ${suffix}`;
}

function formatDay(day: string | null | undefined): string {
  if (!day) return '—';
  const parsed = new Date(`${day}T00:00:00`);
  if (Number.isNaN(parsed.getTime())) return day;
  return parsed.toLocaleDateString(undefined, { month: 'short', day: 'numeric', weekday: 'short' });
}

export default function ReplayPage() {
  const [period, setPeriod] = useState<PeriodKey>('THIS_MONTH');
  const [summary, setSummary] = useState<ReplaySummaryData | null>(null);
  const [loading, setLoading] = useState(false);
  const [syncing, setSyncing] = useState(false);

  const loadSummary = async (p: PeriodKey) => {
    const replay = desktop?.replay;
    if (!replay) return;
    setLoading(true);
    try {
      const data = await replay.summary(p);
      setSummary(data);
    } finally {
      setLoading(false);
    }
  };

  useEffect(() => {
    void loadSummary(period);
  }, [period]);

  const handleSync = async () => {
    const drive = desktop?.drive;
    if (!drive) return;
    setSyncing(true);
    try {
      await drive.syncNow(true);
      await loadSummary(period);
    } finally {
      setSyncing(false);
    }
  };

  const heroArt =
    summary?.songs[0]?.song.thumbnailUrl ||
    summary?.artists[0]?.artworkUrl ||
    summary?.albums[0]?.artworkUrl ||
    null;

  const playReplayTrack = (item: ReplaySummaryData['songs'][number]) => {
    const { song } = item;
    if (!song.videoId) return;
    usePlayer.getState().playTrack(
      {
        videoId: song.videoId,
        title: song.title,
        artists: song.artist ? [{ name: song.artist, id: song.artistId ?? null }] : [],
        album: song.albumName ? { name: song.albumName, id: song.albumId ?? null } : null,
        durationSec: null,
        explicit: false,
        thumbnail: song.thumbnailUrl ?? null,
        index: null,
        plays: null,
      },
      { title: 'Replay Top Songs', type: 'other' },
    );
  };

  return (
    <div className={settingsUi.centered}>
      <PageHeader title={summary?.label ? `Replay · ${summary.label}` : 'Replay'} />
      <div className={settingsUi.body}>
        {!config.desktop || !desktop?.replay ? (
          <section className={settingsUi.group}>
            <div className={settingsUi.integrationPlain}>
              <span className={settingsUi.integrationName}>
                Replay stats and Google Drive sync are available in the{' '}
                {desktop?.platform === 'darwin' ? 'BitChord Mac app' : 'BitChord Windows app'}.
              </span>
            </div>
          </section>
        ) : (
          <>
            <div className="mb-5 flex flex-wrap items-center justify-between gap-3">
              <div className="inline-flex flex-wrap gap-1.5 rounded-[14px] bg-quinary p-1 ring-1 ring-white/10">
                {PERIODS.map((item) => {
                  const active = period === item.key;
                  return (
                    <button
                      key={item.key}
                      type="button"
                      onClick={() => setPeriod(item.key)}
                      className={
                        active
                          ? 'rounded-[10px] bg-key px-3 py-1.5 type-callout-emphasized text-white shadow-xs'
                          : 'rounded-[10px] px-3 py-1.5 type-callout text-secondary transition-colors hover:text-primary'
                      }
                    >
                      {item.label}
                    </button>
                  );
                })}
              </div>
              <div className="flex items-center gap-2">
                {desktop.drive && (
                  <button
                    type="button"
                    disabled={syncing}
                    onClick={() => void handleSync()}
                    className={settingsUi.inlineButton}
                  >
                    <span className="inline-flex items-center gap-1.5">
                      <RefreshCw size={13} className={syncing ? 'animate-spin' : ''} />
                      {syncing ? 'Syncing…' : 'Sync Stats'}
                    </span>
                  </button>
                )}
                <PrefetchLink to="/settings/backup-restore" className={settingsUi.inlineButton}>
                  <span className="inline-flex items-center gap-1.5">
                    <Cloud size={13} />
                    Drive &amp; Backup
                  </span>
                </PrefetchLink>
              </div>
            </div>

            <section className="relative mb-5 overflow-hidden rounded-[18px] bg-quinary p-5 shadow-[0_10px_32px_rgb(0_0_0/0.25)] ring-1 ring-white/10">
              {heroArt && (
                <div
                  aria-hidden="true"
                  className="pointer-events-none absolute inset-0 scale-125 bg-cover bg-center opacity-25 blur-3xl"
                  style={{ backgroundImage: `url(${artworkAtPixels(heroArt, 256)})` }}
                />
              )}
              <div className="relative z-1 grid grid-cols-2 gap-4 sm:grid-cols-4">
                <div>
                  <div className="flex items-center gap-1.5 type-callout text-secondary">
                    <Clock size={14} />
                    <span>Listening Time</span>
                  </div>
                  <div className="mt-1 type-title-1 text-primary">
                    {summary ? formatDurationMs(summary.totalMs) : loading ? '…' : '0 min'}
                  </div>
                </div>
                <div>
                  <div className="flex items-center gap-1.5 type-callout text-secondary">
                    <BarChart3 size={14} />
                    <span>Total Plays</span>
                  </div>
                  <div className="mt-1 type-title-1 text-primary">
                    {summary ? summary.totalPlays.toLocaleString() : loading ? '…' : '0'}
                  </div>
                </div>
                <div>
                  <div className="flex items-center gap-1.5 type-callout text-secondary">
                    <Disc3 size={14} />
                    <span>Unique Songs</span>
                  </div>
                  <div className="mt-1 type-title-1 text-primary">
                    {summary ? summary.distinctSongs.toLocaleString() : loading ? '…' : '0'}
                  </div>
                </div>
                <div>
                  <div className="flex items-center gap-1.5 type-callout text-secondary">
                    <Users size={14} />
                    <span>Artists</span>
                  </div>
                  <div className="mt-1 type-title-1 text-primary">
                    {summary ? summary.distinctArtists.toLocaleString() : loading ? '…' : '0'}
                  </div>
                </div>
              </div>
              {summary && (summary.peakHour != null || summary.busiestDay) && (
                <div className="relative z-1 mt-4 flex flex-wrap gap-4 border-t border-white/10 pt-3 type-callout text-secondary">
                  <span>Peak hour: <strong className="text-primary">{formatHour(summary.peakHour)}</strong></span>
                  <span>Busiest day: <strong className="text-primary">{formatDay(summary.busiestDay)}</strong></span>
                </div>
              )}
            </section>

            {summary && summary.totalPlays === 0 && summary.totalMs === 0 && (
              <section className={`${settingsUi.group} mb-5 p-6 text-center`}>
                <p className="type-title-3 text-primary">No listening history yet for this period</p>
                <p className="mt-1 type-body text-secondary">
                  Play music here or sync your Android BitChord stats via Google Drive or a backup JSON file.
                </p>
              </section>
            )}

            {summary && summary.songs.length > 0 && (
              <>
                <h2 className={settingsUi.sectionHeader}>Top Songs</h2>
                <section className={settingsUi.group}>
                  {summary.songs.map(({ song, ms, plays }, idx) => (
                    <button
                      key={`${song.videoId}-${idx}`}
                      type="button"
                      disabled={!song.videoId}
                      onClick={() => playReplayTrack({ song, ms, plays })}
                      className={`${settingsUi.row} w-full cursor-pointer text-start disabled:cursor-default`}
                    >
                      <div className="flex min-w-0 flex-1 items-center gap-3">
                        <span className="w-5 text-center type-callout-emphasized text-secondary">{idx + 1}</span>
                        {song.thumbnailUrl ? (
                          <img
                            src={artworkAtPixels(song.thumbnailUrl, 96)}
                            alt=""
                            className="size-10 flex-none rounded-[8px] object-cover"
                            referrerPolicy="no-referrer"
                          />
                        ) : (
                          <span className="grid size-10 flex-none place-items-center rounded-[8px] bg-quaternary text-secondary">
                            <Play size={14} />
                          </span>
                        )}
                        <div className="min-w-0 flex-1">
                          <div className="truncate type-body-emphasized text-primary">{song.title}</div>
                          <div className="truncate type-callout text-secondary">{song.artist}</div>
                        </div>
                      </div>
                      <div className="ml-3 text-right">
                        <div className="type-body-reduced text-primary">{formatDurationMs(ms)}</div>
                        <div className="type-callout text-secondary">{plays} plays</div>
                      </div>
                    </button>
                  ))}
                </section>
              </>
            )}

            {summary && summary.artists.length > 0 && (
              <>
                <h2 className={settingsUi.sectionHeader}>Top Artists</h2>
                <section className={settingsUi.group}>
                  {summary.artists.map((artist, idx) => (
                    <div key={`${artist.title}-${idx}`} className={settingsUi.row}>
                      <div className="flex min-w-0 flex-1 items-center gap-3">
                        <span className="w-5 text-center type-callout-emphasized text-secondary">{idx + 1}</span>
                        {artist.artworkUrl ? (
                          <img
                            src={artworkAtPixels(artist.artworkUrl, 96)}
                            alt=""
                            className="size-10 flex-none rounded-full object-cover"
                            referrerPolicy="no-referrer"
                          />
                        ) : (
                          <span className="grid size-10 flex-none place-items-center rounded-full bg-quaternary type-callout-emphasized text-secondary">
                            {artist.title.slice(0, 1).toUpperCase()}
                          </span>
                        )}
                        <div className="min-w-0 flex-1">
                          <div className="truncate type-body-emphasized text-primary">{artist.title}</div>
                          {artist.subtitle && (
                            <div className="truncate type-callout text-secondary">{artist.subtitle}</div>
                          )}
                        </div>
                      </div>
                      <div className="ml-3 text-right">
                        <div className="type-body-reduced text-primary">{formatDurationMs(artist.ms)}</div>
                        <div className="type-callout text-secondary">{artist.plays} plays</div>
                      </div>
                    </div>
                  ))}
                </section>
              </>
            )}

            {summary && summary.albums.length > 0 && (
              <>
                <h2 className={settingsUi.sectionHeader}>Top Albums</h2>
                <section className={settingsUi.group}>
                  {summary.albums.map((album, idx) => (
                    <div key={`${album.title}-${idx}`} className={settingsUi.row}>
                      <div className="flex min-w-0 flex-1 items-center gap-3">
                        <span className="w-5 text-center type-callout-emphasized text-secondary">{idx + 1}</span>
                        {album.artworkUrl ? (
                          <img
                            src={artworkAtPixels(album.artworkUrl, 96)}
                            alt=""
                            className="size-10 flex-none rounded-[8px] object-cover"
                            referrerPolicy="no-referrer"
                          />
                        ) : (
                          <span className="grid size-10 flex-none place-items-center rounded-[8px] bg-quaternary text-secondary">
                            <Disc3 size={15} />
                          </span>
                        )}
                        <div className="min-w-0 flex-1">
                          <div className="truncate type-body-emphasized text-primary">{album.title}</div>
                          {album.subtitle && (
                            <div className="truncate type-callout text-secondary">{album.subtitle}</div>
                          )}
                        </div>
                      </div>
                      <div className="ml-3 text-right">
                        <div className="type-body-reduced text-primary">{formatDurationMs(album.ms)}</div>
                        <div className="type-callout text-secondary">{album.plays} plays</div>
                      </div>
                    </div>
                  ))}
                </section>
              </>
            )}

            {summary && summary.peers.length > 0 && (
              <>
                <h2 className={settingsUi.sectionHeader}>Synced Devices Included</h2>
                <section className={settingsUi.group}>
                  {summary.peers.map((dev) => {
                    const isPhone = /android|phone|pixel|galaxy|xiaomi|oneplus/i.test(dev.name);
                    return (
                      <div key={dev.deviceId} className={settingsUi.row}>
                        <div className="flex min-w-0 flex-1 items-center gap-3">
                          <span className={settingsUi.rowIcon}>
                            {isPhone ? <Smartphone size={18} /> : <Laptop size={18} />}
                          </span>
                          <div className="min-w-0 flex-1">
                            <div className="truncate type-body-emphasized text-primary">{dev.name}</div>
                            <div className="type-callout text-secondary">
                              {Object.keys(dev.months).length} synced month(s)
                            </div>
                          </div>
                        </div>
                        <span className={settingsUi.value}>
                          {dev.updatedAt > 0 ? new Date(dev.updatedAt).toLocaleDateString() : '—'}
                        </span>
                      </div>
                    );
                  })}
                </section>
              </>
            )}
          </>
        )}
      </div>
    </div>
  );
}
