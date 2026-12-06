import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { Track } from '@/data/music/types';

const {
  fetchRadioMock,
  findArtistPageIdMock,
  searchSongsMock,
  albumPageForMock,
  artistPageForMock,
  playerState,
} = vi.hoisted(() => {
  const state = {
    queue: [] as Array<{ track: Track }>,
    index: -1,
    nowPlaying: null as { videoId: string } | null,
    playTrack: vi.fn(),
    setAutoplay: vi.fn(),
    clearUpNext: vi.fn(),
    playNext: vi.fn(),
  };
  return {
    fetchRadioMock: vi.fn(),
    findArtistPageIdMock: vi.fn(),
    searchSongsMock: vi.fn(),
    albumPageForMock: vi.fn(),
    artistPageForMock: vi.fn(),
    playerState: state,
  };
});

vi.mock('@/data/music/api', () => ({
  fetchRadio: fetchRadioMock,
  findArtistPageId: findArtistPageIdMock,
  searchSongs: searchSongsMock,
}));

vi.mock('@/shell/nowPlayingLinks', () => ({
  albumPageFor: albumPageForMock,
  artistPageFor: artistPageForMock,
}));

vi.mock('@/state/player', () => ({
  usePlayer: {
    getState: () => playerState,
  },
}));

import {
  getTrackArtistCredits,
  immediateAlbumRoute,
  immediateArtistRoute,
  resolveAlbumRoute,
  resolveArtistRoute,
  startTrackRadio,
} from './trackActions';

const sampleTrack: Track = {
  videoId: 'seed-1',
  title: 'Scene Track',
  artists: [
    { name: 'Sushin Shyam', id: 'UC_SUSHIN' },
    { name: 'Vaasi', id: null },
  ],
  album: { name: 'Scene', id: 'MPREb_SCENE' },
  durationSec: 200,
  explicit: false,
  thumbnail: null,
  index: null,
  plays: null,
};

const radioCandidate: Track = {
  videoId: 'next-1',
  title: 'Next Radio Song',
  artists: [{ name: 'Other Artist', id: 'UC_OTHER' }],
  album: null,
  durationSec: 190,
  explicit: false,
  thumbnail: null,
  index: null,
  plays: null,
};

describe('trackActions', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    playerState.queue = [];
    playerState.index = -1;
    playerState.nowPlaying = null;
    playerState.playTrack.mockImplementation((track: Track) => {
      playerState.queue = [{ track }];
      playerState.index = 0;
      playerState.nowPlaying = { videoId: track.videoId };
    });
  });

  it('extracts multiple artist credits and builds immediate routes', () => {
    const credits = getTrackArtistCredits(sampleTrack);
    expect(credits).toHaveLength(2);
    expect(credits.map((c) => c.name)).toEqual(['Sushin Shyam', 'Vaasi']);
    expect(immediateAlbumRoute(sampleTrack)).toBe('/album/MPREb_SCENE');
    expect(immediateArtistRoute(credits[0]!)).toBe('/artist/UC_SUSHIN');
    expect(immediateArtistRoute(credits[1]!)).toBeNull();
    expect(immediateAlbumRoute({ ...sampleTrack, album: { name: 'Addon', id: 'src:1' } })).toBeNull();
  });

  it('resolves missing album and artist routes through link helpers', async () => {
    albumPageForMock.mockResolvedValue('/album/MPREb_FOUND');
    artistPageForMock.mockResolvedValue('/artist/UC_VAASI');

    await expect(resolveAlbumRoute({ ...sampleTrack, album: { name: 'Scene', id: null } })).resolves.toBe(
      '/album/MPREb_FOUND',
    );
    await expect(resolveArtistRoute(sampleTrack, { name: 'Vaasi', id: null })).resolves.toBe('/artist/UC_VAASI');
  });

  it('starts playback and populates radio queue for a non-active track', async () => {
    fetchRadioMock.mockResolvedValue({
      candidates: [{ track: radioCandidate, isVideo: false }],
      seedIsVideo: false,
    });

    await startTrackRadio(sampleTrack);

    expect(playerState.playTrack).toHaveBeenCalledWith(sampleTrack, {
      title: 'Scene Track Radio',
      type: 'radio',
      id: 'RDAMVMseed-1',
    });
    expect(playerState.setAutoplay).toHaveBeenCalledWith(true);
    expect(playerState.clearUpNext).toHaveBeenCalledTimes(1);
    expect(playerState.playNext).toHaveBeenCalledWith([radioCandidate], {
      title: 'Scene Track Radio',
      type: 'radio',
      id: 'RDAMVMseed-1',
    });
  });

  it('keeps active track playing when starting radio from now-playing', async () => {
    playerState.queue = [{ track: sampleTrack }];
    playerState.index = 0;
    playerState.nowPlaying = { videoId: 'seed-1' };
    fetchRadioMock.mockResolvedValue({
      candidates: [{ track: radioCandidate, isVideo: false }],
      seedIsVideo: false,
    });

    await startTrackRadio(sampleTrack);

    expect(playerState.playTrack).not.toHaveBeenCalled();
    expect(playerState.setAutoplay).toHaveBeenCalledWith(true);
    expect(playerState.clearUpNext).toHaveBeenCalledTimes(1);
    expect(playerState.playNext).toHaveBeenCalledWith([radioCandidate], {
      title: 'Scene Track Radio',
      type: 'radio',
      id: 'RDAMVMseed-1',
    });
  });
});
