import { create } from 'zustand';

export type AudioQualityLevel = 'low' | 'high' | 'lossless' | 'hires';

export const AUDIO_QUALITIES: readonly { value: AudioQualityLevel; label: string }[] = [
  { value: 'low', label: 'Low' },
  { value: 'high', label: 'High' },
  { value: 'lossless', label: 'Lossless' },
  { value: 'hires', label: 'Hi-Res Lossless' },
];

const STORAGE_KEY = 'bitchord:audio-quality';

interface AudioQualityData {
  wifiQuality: AudioQualityLevel;
  cellularQuality: AudioQualityLevel;
  atmos: boolean;
}

const VALID = new Set<string>(['low', 'high', 'lossless', 'hires']);

function loadInitial(): AudioQualityData {
  const defaults: AudioQualityData = { wifiQuality: 'hires', cellularQuality: 'high', atmos: false };
  try {
    const raw = JSON.parse(localStorage.getItem(STORAGE_KEY) ?? '{}') as Partial<AudioQualityData>;
    return {
      wifiQuality: raw.wifiQuality && VALID.has(raw.wifiQuality) ? raw.wifiQuality : defaults.wifiQuality,
      cellularQuality:
        raw.cellularQuality && VALID.has(raw.cellularQuality) ? raw.cellularQuality : defaults.cellularQuality,
      atmos: Boolean(raw.atmos),
    };
  } catch {
    return defaults;
  }
}

interface AudioQualityState extends AudioQualityData {
  setWifiQuality: (q: AudioQualityLevel) => void;
  setCellularQuality: (q: AudioQualityLevel) => void;
  setAtmos: (on: boolean) => void;
}

export const useAudioQualitySettings = create<AudioQualityState>()((set, get) => {
  const save = (patch: Partial<AudioQualityData>) => {
    set(patch);
    const { wifiQuality, cellularQuality, atmos } = get();
    try {
      localStorage.setItem(STORAGE_KEY, JSON.stringify({ wifiQuality, cellularQuality, atmos }));
    } catch {
      // Ignore storage quota errors
    }
  };
  return {
    ...loadInitial(),
    setWifiQuality: (wifiQuality) => save({ wifiQuality }),
    setCellularQuality: (cellularQuality) => save({ cellularQuality }),
    setAtmos: (atmos) => save({ atmos }),
  };
});
