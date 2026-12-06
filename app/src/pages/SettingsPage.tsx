import { useEffect, useState, type ComponentType, type ReactNode } from 'react';
import {
  ChevronRight,
  Download,
  Globe,
  Palette,
  PlayCircle,
  Puzzle,
  Search,
  User,
  Users,
  Volume2,
  X,
} from 'lucide-react';
import { ensureAddonsLoaded, useAddons } from '@/addons/store';
import { config } from '@/config';
import { desktop } from '@/desktop';
import { LiquidSwitch } from '@/components/LiquidSwitch';
import { PageHeader } from '@/components/PageHeader';
import { PrefetchLink } from '@/components/PrefetchLink';
import { useParty } from '@/party/useParty';
import { Select } from '@/components/Select';
import { AUDIO_QUALITIES, useAudioQualitySettings, type AudioQualityLevel } from './audioQualityStore';
import { settingsUi } from './settingsStyles';

export function Glyph({ Icon, color, ink }: { Icon: ComponentType<{ size?: number }>; color: string; ink?: string }) {
  return (
    <span className={settingsUi.integrationIcon} style={{ backgroundColor: color, ...(ink && { color: ink }) }}>
      <Icon size={15} />
    </span>
  );
}

export function LinkRow({ to, icon, title, value }: { to: string; icon?: ReactNode; title: string; value?: string | null }) {
  return (
    <PrefetchLink to={to} className={`${icon ? settingsUi.integration : settingsUi.integrationPlain} ${settingsUi.linkRow}`}>
      {icon}
      <span className={settingsUi.integrationName}>{title}</span>
      <span className={settingsUi.value}>
        {value}
        <ChevronRight size={16} />
      </span>
    </PrefetchLink>
  );
}

/** A grouped card of navigation rows. */
function Card({ children, className = 'mb-4' }: { children: ReactNode; className?: string }) {
  return <section className={`${settingsUi.group} ${className}`.trim()}>{children}</section>;
}

/** Settings -> Addons, with how many are on. */
function AddonsLinkRow() {
  const sources = useAddons((s) => s.sources);
  const loaded = useAddons((s) => s.loaded);
  useEffect(() => void ensureAddonsLoaded(), []);
  const on = sources.filter((s) => s.enabled).length;
  const value = !loaded ? null : sources.length === 0 ? 'None' : on === 1 ? '1 on' : `${on} on`;
  return <LinkRow to="/settings/addons" icon={<Puzzle size={20} />} title="Addons" value={value} />;
}

/** Main settings page, mirroring the Android SettingsSheet layout. */
export default function SettingsPage() {
  const party = useParty();
  const [query, setQuery] = useState('');
  const q = query.trim().toLowerCase();
  const match = (title: string) => !q || title.toLowerCase().includes(q);
  const accountMatch = match('Accounts') || match('Account & Integrations');
  const addonsMatch = config.desktop && (match('Addons') || match('Sources'));
  const generalMatch = [
    'Downloads',
    'Playback',
    'Appearance',
    'Language',
    'Addons',
  ].some((title) => match(title));

  const wifiQuality = useAudioQualitySettings((s) => s.wifiQuality);
  const setWifiQuality = useAudioQualitySettings((s) => s.setWifiQuality);
  const atmos = useAudioQualitySettings((s) => s.atmos);
  const setAtmos = useAudioQualitySettings((s) => s.setAtmos);

  return (
    <div className={settingsUi.centered}>
      <PageHeader title="Settings" />
      <div className={settingsUi.body}>
        <div className="relative mb-3">
          <form className="relative flex items-center" role="search" onSubmit={(e) => e.preventDefault()}>
            <Search size={15} strokeWidth={2.4} className="pointer-events-none absolute left-2.5 text-secondary" aria-hidden="true" />
            <input
              className="h-[38px] w-full rounded-pill border border-search-border bg-page pt-1.5 pr-[30px] pb-[5px] pl-7 type-body text-primary placeholder:text-tertiary [&::-webkit-search-cancel-button]:hidden"
              type="search"
              value={query}
              placeholder="Search settings"
              aria-label="Search settings"
              autoComplete="off"
              spellCheck={false}
              onChange={(e) => setQuery(e.currentTarget.value)}
            />
            {query && (
              <button
                type="button"
                className="absolute right-[9px] grid size-4 place-items-center rounded-full bg-tertiary text-page"
                aria-label="Clear"
                onClick={() => setQuery('')}
              >
                <X size={12} strokeWidth={3} />
              </button>
            )}
          </form>
        </div>

        {/* Accounts */}
        {(accountMatch || match('Listen Together')) && (
          <>
            <h2 className={settingsUi.sectionHeaderFirst}>Accounts</h2>
            <Card>
              {accountMatch && (
                <LinkRow to="/settings/account" icon={<User size={20} />} title="Account & Integrations" value="YouTube Music, Spotify, Discord and more" />
              )}
              {match('Listen Together') && (
                <LinkRow to="/settings/listen-together" icon={<Users size={20} />} title="Listen Together" value={party.code ? `In party ${party.code}` : 'Listen in sync with friends'} />
              )}
            </Card>
          </>
        )}

        {/* Audio Quality section */}
        {(match('Audio Quality') || match('Quality') || match('Dolby Atmos') || match('Bit-Perfect')) && (
          <>
            <h2 className={settingsUi.sectionHeader}>Audio Quality</h2>
            <Card>
              <LinkRow
                to="/settings/audio-quality"
                icon={<Volume2 size={20} />}
                title="Audio Quality & Output"
                value={
                  config.desktop
                    ? desktop?.platform === 'darwin'
                      ? 'Lossless addons & Bit-Perfect CoreAudio'
                      : desktop?.platform === 'linux'
                        ? 'Lossless addons & Bit-Perfect ALSA'
                        : 'Lossless addons & Bit-Perfect WASAPI'
                    : 'Sources & streaming quality'
                }
              />
              {match('Quality') && (
                <label className={settingsUi.controlRow}>
                  <span className={settingsUi.rowIcon} aria-hidden="true"><Volume2 size={18} /></span>
                  <span className={settingsUi.rowLabel}>Quality</span>
                  <Select<AudioQualityLevel>
                    label="Quality"
                    value={wifiQuality}
                    options={AUDIO_QUALITIES}
                    onChange={setWifiQuality}
                  />
                </label>
              )}
              {match('Dolby Atmos') && (
                <label className={settingsUi.controlRow} style={{ marginBottom: 11 }}>
                  <span className={settingsUi.rowLabel}>Dolby Atmos</span>
                  <LiquidSwitch checked={atmos} onChange={setAtmos} />
                </label>
              )}
            </Card>
          </>
        )}

        {/* General settings */}
        {generalMatch && (
          <Card>
            {addonsMatch && <AddonsLinkRow />}
            {match('Downloads') && (
              <LinkRow to="/settings/downloads" icon={<Download size={20} />} title="Downloads" value="Offline playback" />
            )}
            {match('Playback') && (
              <LinkRow to="/settings/playback" icon={<PlayCircle size={20} />} title="Playback" value="Autoplay and crossfade" />
            )}
            {match('Appearance') && (
              <LinkRow to="/settings/appearance" icon={<Palette size={20} />} title="Appearance" value="Theme and artwork" />
            )}
            {match('Language') && (
              <LinkRow to="/settings/language" icon={<Globe size={20} />} title="Language" value="App language" />
            )}
          </Card>
        )}
      </div>
    </div>
  );
}
