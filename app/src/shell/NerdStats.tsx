import { useUpgrades } from '@/addons/upgrade';
import type { NowPlaying } from '@/state/player';
import { usePlayer } from '@/state/player';

/**
 * Stats for nerds, under the artist in the full-screen player (the phone's
 * SleeveNerdStats): the stream as it plays. Nothing at all while the setting is off.
 */
export function NerdStats() {
  const show = usePlayer((s) => s.showNerdStats);
  const nowPlaying = usePlayer((s) => s.nowPlaying);
  const upgrading = useUpgrades((s) => !!nowPlaying && s.upgrading.includes(nowPlaying.videoId));
  if (!show || !nowPlaying) return null;
  const stream = describeStream(nowPlaying);
  return (
    // The phone's shadow: free on the dark mesh, and what keeps it legible over a bright music video.
    <div className="mt-1 flex min-w-0 flex-col gap-px type-[500_11px/14px] tabular-nums [text-shadow:0_1px_4px_rgb(0_0_0/0.55)]">
      <span className="truncate text-secondary">
        {stream ?? 'Measuring the stream…'}
        {/* The phone's "Upgrading Quality": a second look is running on the addons. */}
        {upgrading && ' · Upgrading quality…'}
      </span>
    </div>
  );
}

/** "Opus · 48 kHz · 141 kbps · Stereo · itag 251 · VISIONOS direct", as much as is known. */
function describeStream(np: NowPlaying): string | null {
  const s = np.stream;
  if (!s) return null;
  const parts = [
    s.codec,
    s.bitDepth ? `${s.bitDepth}-bit` : null,
    s.sampleRateHz ? `${+(s.sampleRateHz / 1000).toFixed(1)} kHz` : null,
    s.bitrateKbps ? `${s.bitrateKbps} kbps` : null,
    s.channels ? ({ 1: 'Mono', 2: 'Stereo' } as Record<number, string>)[s.channels] ?? `${s.channels} channels` : null,
    s.itag ? `itag ${s.itag}` : null,
    // An addon by name ("Unified addon"); YouTube by client and mode ("VISIONOS direct").
    s.mode === 'addon' ? `${s.client} addon` : `${s.client} ${s.mode}`,
  ];
  return parts.filter(Boolean).join(' · ');
}
