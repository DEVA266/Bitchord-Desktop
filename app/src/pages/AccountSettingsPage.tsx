import { useEffect, useState } from 'react';
import { SiDiscord, SiSpotify, SiYoutubemusic } from 'react-icons/si';
import { MdOutlineExtension } from 'react-icons/md';
import { Cloud, History } from 'lucide-react';
import { config } from '@/config';
import { desktop } from '@/desktop';
import { PageHeader } from '@/components/PageHeader';
import { PrefetchLink } from '@/components/PrefetchLink';
import { useDiscord } from '@/extension/useDiscord';
import { useExtension } from '@/extension/useExtension';
import { useYtAuth } from '@/extension/useYtAuth';
import { useHistorySettings } from '@/playback/historyReporting';
import { Glyph, LinkRow } from './SettingsPage';
import { CanvasToggle, DiscordIntegration, SpotifyIntegration, Toggle } from './IntegrationSettings';
import { settingsUi } from './settingsStyles';

function youtubeText(auth: ReturnType<typeof useYtAuth>): string {
  if (auth.state === 'checking') return 'Checking…';
  if (auth.state === 'unavailable') return 'Needs the extension';
  const { browserSignedIn, connected, active } = auth.auth;
  if (!browserSignedIn) return 'Not signed in';
  if (!connected) return 'Disconnected';
  return active ? active.name : 'Signed in';
}

/** Account Management (AccountScreen on the phone): integrations and account-scoped toggles. */
export default function AccountSettingsPage() {
  const extension = useExtension();
  const yt = useYtAuth();
  const discord = useDiscord();
  const shareHistory = useHistorySettings((s) => s.share);
  const setShareHistory = useHistorySettings((s) => s.setShare);
  const [driveInfo, setDriveInfo] = useState<{ account?: string | null; linkedEmail?: string | null } | null>(null);
  const [driveError, setDriveError] = useState<string | null>(null);

  useEffect(() => {
    const drive = desktop?.drive;
    if (!drive) return;
    void drive.state().then((st) => setDriveInfo(st.config)).catch(() => {});
    return drive.onStateChange((raw) => {
      const cfg = (raw as { config?: { account?: string | null; linkedEmail?: string | null } })?.config;
      if (cfg) setDriveInfo(cfg);
    });
  }, []);
  const present = extension.state === 'present';
  const discordText =
    discord.state === 'ready' && discord.discord.connected
      ? discord.discord.enabled
        ? 'On'
        : 'Off'
      : discord.state === 'ready' && discord.discord.available
        ? 'Not connected'
        : null;

  return (
    <div className={settingsUi.centered}>
      <PageHeader title="Account & Integrations" back fallback="/settings" />
      <div className={settingsUi.body}>
        <section className={settingsUi.group}>
          <div className={settingsUi.integration}>
            <Glyph Icon={SiYoutubemusic} color="#ffffff" ink="#ff0033" />
            <span className={settingsUi.integrationName}>YouTube Music</span>
            <span className={settingsUi.value}>{youtubeText(yt)}</span>
            {desktop?.yt && (() => {
              const ytDesktop = desktop.yt!;
              return yt.state === 'ready' && yt.auth.browserSignedIn ? (
                <div className="flex items-center gap-2">
                  <button
                    type="button"
                    className={settingsUi.inlineButton}
                    onClick={() => void ytDesktop.openSignIn(true)}
                  >
                    Switch Account
                  </button>
                  <button
                    type="button"
                    className={settingsUi.inlineButton}
                    onClick={() => void ytDesktop.signOut()}
                  >
                    Sign Out
                  </button>
                </div>
              ) : (
                <button
                  type="button"
                  className="ml-2 rounded-[12px] bg-key px-3 py-[4px] type-callout-emphasized text-white transition-[filter] hover:brightness-110"
                  onClick={() => void ytDesktop.openSignIn(false)}
                >
                  Sign In with Google
                </button>
              );
            })()}
          </div>
          <div className={settingsUi.integration}>
            <Glyph Icon={SiSpotify} color="#1ed760" />
            <span className={settingsUi.integrationName}>Spotify</span>
            {present ? <SpotifyIntegration /> : <span className={settingsUi.value}>Needs the extension</span>}
          </div>
          {config.desktop && desktop?.drive && (
            <div className={settingsUi.integration}>
              <Cloud size={20} className="text-secondary" />
              <span className={settingsUi.integrationName}>Google Drive Sync</span>
              <span className={settingsUi.value}>
                {driveInfo?.account || (driveInfo?.linkedEmail ? `${driveInfo.linkedEmail} (Linked)` : 'Not connected')}
              </span>
              {!driveInfo?.account && (
                <button
                  type="button"
                  className={settingsUi.inlineButton}
                  onClick={() => {
                    const drive = desktop?.drive;
                    if (!drive) return;
                    setDriveError(null);
                    void drive.connect().catch((e: unknown) => {
                      setDriveError(e instanceof Error ? e.message : String(e));
                    });
                  }}
                >
                  Connect Browser Gmail
                </button>
              )}
            </div>
          )}
          {driveError && (
            <div className="px-4 pb-3 type-callout text-red">{driveError}</div>
          )}
          {present && discord.state === 'ready' && discord.discord.available && (
            <LinkRow to="/settings/discord" icon={<Glyph Icon={SiDiscord} color="#5865f2" />} title="Discord" value={discordText} />
          )}
          {!config.desktop && (
            <LinkRow
              to="/extension"
              icon={<Glyph Icon={MdOutlineExtension} color="#636366" />}
              title="BitChord Extension"
              value={present ? `v${extension.extension.info.version}` : 'Not installed'}
            />
          )}
        </section>
        <section className={`${settingsUi.group} mt-3 empty:hidden`}>
          <Toggle
            label="Share Listening Activity to YouTube"
            detail={
              present && !extension.extension.info.capabilities.includes('yt.stats')
                ? 'Update the BitChord extension to share: this version can’t send plays to YouTube.'
                : 'Songs you play here go to your YouTube Music history and shape its recommendations.'
            }
            icon={<History size={18} />}
            checked={shareHistory}
            onChange={setShareHistory}
          />
          <CanvasToggle />
        </section>
      </div>
    </div>
  );
}
