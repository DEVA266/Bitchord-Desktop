import { AudioLines, Gauge, ListMusic } from 'lucide-react';
import { PageHeader } from '@/components/PageHeader';
import { CROSSFADE_CHOICES, usePlayer } from '@/state/player';
import { Select } from '@/components/Select';
import { Toggle } from './IntegrationSettings';
import { settingsUi } from './settingsStyles';

/** Playback settings: autoplay, crossfade, nerd stats. */
export default function PlaybackSettingsPage() {
  const autoplay = usePlayer((s) => s.autoplay);
  const crossfadeSec = usePlayer((s) => s.crossfadeSec);
  const showNerdStats = usePlayer((s) => s.showNerdStats);
  const { setAutoplay, setCrossfade, setShowNerdStats } = usePlayer.getState();

  return (
    <div className={settingsUi.centered}>
      <PageHeader title="Playback" back fallback="/settings" />
      <div className={settingsUi.body}>
        <section className={settingsUi.group}>
          <Toggle
            label="AutoPlay"
            detail="When the queue ends, keep playing similar music."
            icon={<ListMusic size={18} />}
            checked={autoplay}
            onChange={setAutoplay}
          />
          <label className={settingsUi.controlRow}>
            <span className={settingsUi.rowIcon} aria-hidden="true">
              <AudioLines size={18} />
            </span>
            <span className={settingsUi.rowLabel}>Crossfade</span>
            <Select<number>
              label="Crossfade"
              value={crossfadeSec}
              options={CROSSFADE_CHOICES.map((seconds) => ({
                value: seconds,
                label: seconds === 0 ? 'Off' : `${seconds} seconds`,
              }))}
              onChange={setCrossfade}
            />
          </label>
          <Toggle
            label="Show Stats for Nerds"
            detail="Codec, bitrate and sample rate under the artist in the full-screen player."
            icon={<Gauge size={18} />}
            checked={showNerdStats}
            onChange={setShowNerdStats}
          />
        </section>
      </div>
    </div>
  );
}
