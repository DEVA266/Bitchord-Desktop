import { describe, expect, it } from 'vitest';
import { buildAudioPipeline, calculateStageActivation, formatChannels, formatSampleRate, type AudioPipelineInput } from './audioPipeline';

const baseRuntime = {
  webAudioActive: true,
  audioContextState: 'running' as const,
  outputSampleRateHz: 48000,
  baseLatencyMs: 10,
  outputLatencyMs: 22,
  sinkId: 'default',
  bufferedAheadSec: 18.4,
  playbackRate: 1,
  deckGain: 1,
};

function makeInput(overrides: Partial<AudioPipelineInput> = {}): AudioPipelineInput {
  return {
    nowPlaying: {
      title: 'Test Track',
      stream: {
        codec: 'Opus',
        itag: '251',
        bitrateKbps: 140,
        sampleRateHz: 48000,
        channels: 2,
        bitDepth: null,
        mode: 'SABR',
        client: 'WEB_REMIX',
      },
      format: '251 opus 140kbps',
      loudnessDb: -7.2,
    },
    upgrading: false,
    runtime: baseRuntime,
    volume: 1,
    muted: false,
    crossfadeSec: 0,
    automix: false,
    automixBars: 8,
    mixing: false,
    outputDeviceLabel: 'Speakers (Realtek Audio)',
    platform: 'win32',
    isDesktop: true,
    ...overrides,
  };
}

describe('format helpers', () => {
  it('formats sample rates and channel counts accurately', () => {
    expect(formatSampleRate(44100)).toBe('44.1 kHz');
    expect(formatSampleRate(48000)).toBe('48.0 kHz');
    expect(formatSampleRate(96000)).toBe('96.0 kHz');
    expect(formatSampleRate(null)).toBe('—');
    expect(formatChannels(1)).toBe('Mono');
    expect(formatChannels(2)).toBe('Stereo');
    expect(formatChannels(6)).toBe('6 (Surround)');
  });
});

describe('buildAudioPipeline', () => {
  it('reports lossy YouTube playback honestly', () => {
    const model = buildAudioPipeline(makeInput());
    expect(model.subtitle).toBe('Opus · 48.0 kHz');
    expect(model.stages).toHaveLength(5);

    const track = model.stages[0]!.rows;
    expect(track.find((r) => r.label === 'Source')?.value).toBe('YouTube (WEB_REMIX)');
    expect(track.find((r) => r.label === 'Format')?.value).toBe('Opus (itag 251)');
    expect(track.find((r) => r.label === 'Bit depth')?.value).toBe('—');
    expect(track.find((r) => r.label === 'PCM rate')?.value).toBe('—');

    const resampler = model.stages[2]!.rows;
    expect(resampler.find((r) => r.label === 'I / O rate')?.value).toBe('48.0 kHz → 48.0 kHz');
    expect(resampler.find((r) => r.label === 'Quality')?.value).toBe('Passthrough');

    const dsp = model.stages[3]!.rows;
    expect(dsp.find((r) => r.label === 'Bit-exact')?.value).toBe('No — lossy compressed source');
    expect(dsp.find((r) => r.label === 'Latency')?.value).toBe('32 ms');
  });

  it('computes Hi-Res Lossless PCM rate and flags sample-rate mismatch', () => {
    const model = buildAudioPipeline(
      makeInput({
        nowPlaying: {
          title: 'Hi-Res Track',
          stream: {
            codec: 'FLAC',
            itag: null,
            bitrateKbps: 3120,
            sampleRateHz: 96000,
            channels: 2,
            bitDepth: 24,
            mode: 'addon',
            client: 'Tidal',
          },
          format: 'FLAC 24-bit 96 kHz',
          loudnessDb: null,
        },
      }),
    );

    expect(model.subtitle).toBe('Hi-Res Lossless · 24-bit · 96.0 kHz');
    const track = model.stages[0]!.rows;
    expect(track.find((r) => r.label === 'Bit depth')?.value).toBe('24-bit');
    expect(track.find((r) => r.label === 'PCM rate')?.value).toBe('4608 kbps');

    const resampler = model.stages[2]!.rows;
    expect(resampler.find((r) => r.label === 'Quality')?.value).toBe('Resampled');

    const dsp = model.stages[3]!.rows;
    expect(dsp.find((r) => r.label === 'Bit-exact')?.value).toBe('No — resampled (96.0 kHz → 48.0 kHz)');
  });

  it('reports digital volume reduction before shared-mixer caveat on matched lossless', () => {
    const model = buildAudioPipeline(
      makeInput({
        volume: 0.72,
        nowPlaying: {
          title: 'Matched Lossless',
          stream: {
            codec: 'FLAC',
            itag: null,
            bitrateKbps: 1411,
            sampleRateHz: 48000,
            channels: 2,
            bitDepth: 16,
            mode: 'addon',
            client: 'Qobuz',
          },
          format: null,
          loudnessDb: null,
        },
      }),
    );
    const dsp = model.stages[3]!.rows;
    expect(dsp.find((r) => r.label === 'Bit-exact')?.value).toBe('No — digital volume (72%)');
  });

  it('reports CoreAudio Exclusive Bit-Perfect telemetry on macOS', () => {
    const model = buildAudioPipeline(
      makeInput({
        platform: 'darwin',
        outputDeviceLabel: 'FiiO K7',
        nowPlaying: {
          title: 'Hi-Res Mac Track',
          stream: {
            codec: 'FLAC',
            itag: null,
            bitrateKbps: 2800,
            sampleRateHz: 96000,
            channels: 2,
            bitDepth: 24,
            mode: 'addon',
            client: 'Tidal',
          },
          format: 'FLAC 24-bit 96 kHz',
          loudnessDb: null,
        },
        runtime: {
          ...baseRuntime,
          webAudioActive: false,
          audioContextState: null,
          nativeEngine: true,
          bitExact: true,
          wasapiMode: 'CoreAudio Exclusive (Bit-Perfect)',
          outputDevice: 'FiiO K7',
          outputSampleRateHz: 96000,
          outputBitDepth: 32,
          baseLatencyMs: null,
          outputLatencyMs: null,
        },
      }),
    );

    const dsp = model.stages[3]!.rows;
    expect(dsp.find((r) => r.label === 'Format')?.value).toBe('Bit-Perfect Direct');
    expect(dsp.find((r) => r.label === 'Output API')?.value).toBe('CoreAudio Exclusive (Hog)');
    expect(dsp.find((r) => r.label === 'Bit-exact')?.value).toBe('Yes — CoreAudio Exclusive Bit-Perfect');

    const output = model.stages[4]!.rows;
    expect(output.find((r) => r.label === 'Transport')?.value).toBe('Tauri · macOS CoreAudio');
  });

  it('reports Linux ALSA Direct Bit-Perfect and PipeWire Shared modes accurately', () => {
    const bitPerfectModel = buildAudioPipeline(
      makeInput({
        platform: 'linux',
        outputDeviceLabel: 'USB Audio DAC [hw:CARD=DAC,DEV=0]',
        runtime: {
          ...baseRuntime,
          webAudioActive: false,
          nativeEngine: true,
          outputSampleRateHz: 96000,
          outputBitDepth: 32,
          outputDevice: 'USB Audio DAC [hw:CARD=DAC,DEV=0]',
          wasapiMode: 'ALSA Direct (Bit-Perfect)',
          bitExact: true,
        },
        nowPlaying: {
          title: 'Hi-Res Track',
          stream: {
            codec: 'FLAC',
            itag: null,
            bitrateKbps: 3120,
            sampleRateHz: 96000,
            channels: 2,
            bitDepth: 24,
            mode: 'addon',
            client: 'Tidal',
          },
          format: 'FLAC 24-bit 96 kHz',
          loudnessDb: null,
        },
      }),
    );

    const bpDsp = bitPerfectModel.stages[3]!.rows;
    expect(bpDsp.find((r) => r.label === 'Format')?.value).toBe('Bit-Perfect Direct');
    expect(bpDsp.find((r) => r.label === 'Output API')?.value).toBe('ALSA Direct');
    expect(bpDsp.find((r) => r.label === 'Bit-exact')?.value).toBe('Yes — ALSA Direct Bit-Perfect');
    expect(bitPerfectModel.stages[4]!.rows.find((r) => r.label === 'Transport')?.value).toBe('Tauri · Linux');

    const sharedModel = buildAudioPipeline(
      makeInput({
        platform: 'linux',
        runtime: {
          ...baseRuntime,
          webAudioActive: false,
          nativeEngine: true,
          outputSampleRateHz: 48000,
          outputBitDepth: 32,
          outputDevice: 'System Default (PipeWire / PulseAudio / ALSA)',
          wasapiMode: 'ALSA / PipeWire Shared',
          bitExact: false,
        },
        nowPlaying: {
          title: 'CD Quality',
          stream: {
            codec: 'FLAC',
            itag: null,
            bitrateKbps: 1411,
            sampleRateHz: 48000,
            channels: 2,
            bitDepth: 16,
            mode: 'addon',
            client: 'Qobuz',
          },
          format: null,
          loudnessDb: null,
        },
      }),
    );

    const sharedDsp = sharedModel.stages[3]!.rows;
    expect(sharedDsp.find((r) => r.label === 'Format')?.value).toBe('ALSA / PipeWire Shared Mixer');
    expect(sharedDsp.find((r) => r.label === 'Output API')?.value).toBe('ALSA / PipeWire Shared');
    expect(sharedDsp.find((r) => r.label === 'Bit-exact')?.value).toBe('No — ALSA / PipeWire Shared Mixer');
  });

  it('peaks node activation when the pulse passes the node center and stays 0 when paused', () => {
    expect(calculateStageActivation(100, 20, 300, 0.5, 0)).toBe(0);
    const midProgress = ((100 - 20) / (300 - 20)) * 0.85;
    const atNode = calculateStageActivation(100, 20, 300, midProgress, 1);
    const farFromNode = calculateStageActivation(260, 20, 300, midProgress, 1);
    expect(atNode).toBeGreaterThan(0.95);
    expect(farFromNode).toBe(0);
  });
});
