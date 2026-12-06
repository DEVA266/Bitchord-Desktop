import { useEffect, useState } from 'react';
import { AudioLines, Smartphone, Speaker, Wifi } from 'lucide-react';
import { useAddons } from '@/addons/store';
import { PageHeader } from '@/components/PageHeader';
import { Select } from '@/components/Select';
import { config } from '@/config';
import { desktop, useDesktopSettings, useSetDesktopSettings, type AudioDeviceInfo } from '@/desktop';
import { AUDIO_QUALITIES, useAudioQualitySettings, type AudioQualityLevel } from './audioQualityStore';
import { Toggle } from './IntegrationSettings';
import { settingsUi } from './settingsStyles';

/** Audio quality: sources, streaming ceilings, Dolby Atmos, and native desktop output / Bit-Perfect. */
export default function AudioQualitySettingsPage() {
  const wifiQuality = useAudioQualitySettings((s) => s.wifiQuality);
  const cellularQuality = useAudioQualitySettings((s) => s.cellularQuality);
  const atmos = useAudioQualitySettings((s) => s.atmos);
  const setWifiQuality = useAudioQualitySettings((s) => s.setWifiQuality);
  const setCellularQuality = useAudioQualitySettings((s) => s.setCellularQuality);
  const setAtmos = useAudioQualitySettings((s) => s.setAtmos);

  const directSource = useAddons((s) => s.directSourceStream);
  const setDirectSource = useAddons((s) => s.setDirectSourceStream);

  const { data: desktopSettings } = useDesktopSettings();
  const setDesktopSettings = useSetDesktopSettings();
  const [devices, setDevices] = useState<AudioDeviceInfo[]>([]);

  useEffect(() => {
    if (!config.desktop || !desktop?.audio) return;
    void desktop.audio
      .listDevices()
      .then(setDevices)
      .catch(() => {});
  }, []);

  const isMac = desktop?.platform === 'darwin';
  const deviceOptions = [
    { value: '__default__', label: 'System Default Device' },
    ...devices.map((d) => ({
      value: d.id,
      label: d.isDefault ? `${d.name} (Default)` : d.name,
    })),
  ];

  return (
    <div className={settingsUi.centered}>
      <PageHeader title="Audio Quality" back fallback="/settings" />
      <div className={settingsUi.body}>
        <section className={settingsUi.group}>
          <div className={settingsUi.integrationPlain}>
            <span className={settingsUi.integrationName}>Sources</span>
            <span className={settingsUi.value}>Addons and streams</span>
          </div>
          <Toggle
            label="Direct source stream"
            detail="Wait for enabled addons and play lossless/hi-res streams from the first note, using YouTube Music only as fallback."
            checked={directSource}
            onChange={setDirectSource}
          />
        </section>

        <section className={`${settingsUi.group} mt-3`}>
          <label className={settingsUi.controlRow}>
            <span className={settingsUi.rowIcon} aria-hidden="true">
              <Wifi size={18} />
            </span>
            <span className={settingsUi.rowLabel}>On Wi-Fi</span>
            <Select<AudioQualityLevel> label="On Wi-Fi" value={wifiQuality} options={AUDIO_QUALITIES} onChange={setWifiQuality} />
          </label>
          <label className={settingsUi.controlRow}>
            <span className={settingsUi.rowIcon} aria-hidden="true">
              <Smartphone size={18} />
            </span>
            <span className={settingsUi.rowLabel}>On mobile data</span>
            <Select<AudioQualityLevel>
              label="On mobile data"
              value={cellularQuality}
              options={AUDIO_QUALITIES}
              onChange={setCellularQuality}
            />
          </label>
          <Toggle
            label="Dolby Atmos"
            detail="Play Dolby Atmos mixes where available."
            checked={atmos}
            onChange={setAtmos}
          />
        </section>

        {config.desktop && desktop?.audio && (
          <>
            <h2 className={settingsUi.sectionHeader}>
              {isMac
                ? 'macOS Audio Output (CoreAudio)'
                : desktop.platform === 'linux'
                  ? 'Linux Audio Output'
                  : 'Windows Audio Output'}
            </h2>
            <section className={settingsUi.group}>
              <label className={settingsUi.controlRow}>
                <span className={settingsUi.rowIcon} aria-hidden="true">
                  <Speaker size={18} />
                </span>
                <span className={settingsUi.rowLabel}>Output device</span>
                <Select
                  label="Output device"
                  value={desktopSettings?.outputDeviceId || '__default__'}
                  options={deviceOptions}
                  onChange={(value) => {
                    setDesktopSettings.mutate({
                      outputDeviceId: value === '__default__' ? null : value,
                    });
                  }}
                />
              </label>
              <Toggle
                label={
                  isMac
                    ? 'Bit-Perfect Mode (CoreAudio Exclusive)'
                    : desktop.platform === 'linux'
                      ? 'Bit-Perfect Mode (ALSA Direct Hardware)'
                      : 'Bit-Perfect Mode (WASAPI Exclusive)'
                }
                detail={
                  isMac
                    ? 'Enable CoreAudio Exclusive Hog Mode and automatic DAC sample-rate switching so lossless & hi-res tracks play bit-exact without macOS mixer resampling. Applied when the next track loads.'
                    : desktop.platform === 'linux'
                      ? 'Open the ALSA hardware DAC directly so lossless & hi-res tracks play bit-exact at native sample rate and bit depth (falls back to PipeWire/ALSA shared mixer if busy). Applied when the next track loads.'
                      : 'Bypass the Windows audio mixer in Exclusive Mode so lossless & hi-res tracks play bit-exact at native sample rate and bit depth. Applied when the next track loads.'
                }
                icon={<AudioLines size={18} />}
                checked={desktopSettings?.bitPerfect ?? false}
                onChange={(bitPerfect) => setDesktopSettings.mutate({ bitPerfect })}
              />
            </section>
          </>
        )}
      </div>
    </div>
  );
}
