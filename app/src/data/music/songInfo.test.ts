import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { Track } from './types';

const { getMusicClientMock, fetchAlbumMock, fetchTrackLinksMock } = vi.hoisted(() => ({
  getMusicClientMock: vi.fn(),
  fetchAlbumMock: vi.fn(),
  fetchTrackLinksMock: vi.fn(),
}));

vi.mock('@/playback/youtube/innertube', () => ({
  getMusicClient: getMusicClientMock,
}));

vi.mock('./api', () => ({
  fetchAlbum: fetchAlbumMock,
  fetchTrackLinks: fetchTrackLinksMock,
}));

import {
  compactCount,
  extractReleasedOn,
  extractYearFromText,
  fetchSongInfo,
  formatPlayCount,
  formatReleaseDate,
} from './songInfo';

const baseTrack: Track = {
  videoId: 'vid-123',
  title: 'Test Track',
  artists: [{ name: 'Artist A', id: null }],
  album: null,
  durationSec: 215,
  explicit: false,
  thumbnail: 'https://example.com/art.jpg',
  index: null,
  plays: '19M plays',
};

describe('songInfo helpers', () => {
  beforeEach(() => {
    vi.clearAllMocks();
  });

  it('formats compact counts across scales', () => {
    expect(compactCount(0)).toBe('0');
    expect(compactCount(428)).toBe('428');
    expect(compactCount(1234)).toBe('1.2K');
    expect(compactCount(125_000)).toBe('125K');
    expect(compactCount(1_500_000)).toBe('1.5M');
    expect(compactCount(2_300_000_000)).toBe('2.3B');
    expect(compactCount(-1)).toBeNull();
    expect(compactCount(null)).toBeNull();
  });

  it('extracts and formats release dates and play counts', () => {
    expect(extractReleasedOn('Provided to YouTube\n\nReleased on: 2021-05-14\nAuto-generated')).toBe('2021-05-14');
    expect(formatReleaseDate('2021-05-14')).toBe('May 14, 2021');
    expect(formatReleaseDate('2021-02-30')).toBe('2021-02-30');
    expect(formatReleaseDate('Sep 3, 2011')).toBe('Sep 3, 2011');
    expect(extractYearFromText('Album • 2011')).toBe('2011');
    expect(formatPlayCount('19M plays')).toBe('19M');
  });

  it('enriches YouTube track metadata and stats via InnerTube and track links', async () => {
    fetchTrackLinksMock.mockResolvedValue({
      ...baseTrack,
      album: { name: 'Soundtrack', id: 'MPREb_123' },
      artists: [{ name: 'Artist A', id: 'UC_ARTIST' }],
    });
    getMusicClientMock.mockResolvedValue({
      getInfo: vi.fn().mockResolvedValue({
        basic_info: {
          view_count: 2_450_000,
          like_count: 84_200,
          short_description: 'Provided to YouTube\n\nReleased on: 2024-03-08',
          duration: 215,
        },
        primary_info: {
          published: { toString: () => 'Mar 7, 2024' },
        },
        comments_entry_point_header: {
          comment_count: { toString: () => '1.4K' },
        },
      }),
    });

    const info = await fetchSongInfo(baseTrack);
    expect(info.album).toEqual({ name: 'Soundtrack', id: 'MPREb_123' });
    expect(info.artists).toEqual([{ name: 'Artist A', id: 'UC_ARTIST' }]);
    expect(info.releaseDate).toBe('Mar 8, 2024');
    expect(info.views).toBe('2.5M');
    expect(info.likes).toBe('84.2K');
    expect(info.comments).toBe('1.4K');
    expect(fetchAlbumMock).not.toHaveBeenCalled();
  });

  it('falls back to album subtitle year when description and publish date are absent', async () => {
    fetchAlbumMock.mockResolvedValue({ title: 'Debut', subtitle: 'Album • 2018' });
    getMusicClientMock.mockResolvedValue({
      getInfo: vi.fn().mockResolvedValue({
        basic_info: { view_count: 900, like_count: 50 },
        primary_info: null,
        comments_entry_point_header: null,
      }),
    });

    const info = await fetchSongInfo({
      ...baseTrack,
      album: { name: 'Debut', id: 'MPREb_DEBUT' },
      artists: [{ name: 'Artist A', id: 'UC_A' }],
    });
    expect(info.releaseDate).toBe('2018');
    expect(info.views).toBe('900');
    expect(info.likes).toBe('50');
    expect(info.comments).toBeNull();
  });

  it('handles src: addon tracks without querying YouTube video info', async () => {
    const info = await fetchSongInfo({
      ...baseTrack,
      videoId: 'src:qobuz:99',
      album: { name: 'Hi-Res Album', id: 'src:qobuz:alb:1' },
      plays: null,
    });
    expect(getMusicClientMock).not.toHaveBeenCalled();
    expect(fetchTrackLinksMock).not.toHaveBeenCalled();
    expect(info.videoId).toBe('src:qobuz:99');
    expect(info.album?.name).toBe('Hi-Res Album');
  });
});
