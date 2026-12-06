import { useEffect, useRef, useState } from 'react';
import { getAudio, getPlayhead, usePlayer } from '@/state/player';

export function clock(seconds: number): string {
  if (!Number.isFinite(seconds) || seconds < 0) return '0:00';
  const s = Math.floor(seconds);
  return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, '0')}`;
}

/**
 * A seek line drawn from the media clock each frame while playing, scaling the
 * fill bar directly and updating the time spans once per second: no React state
 * per frame. Shared by the LCD and the full-screen player.
 */
export function useScrubber(pausedByHost = false) {
  const bar = useRef<HTMLDivElement>(null);
  const elapsed = useRef<HTMLSpanElement>(null);
  const remaining = useRef<HTMLSpanElement>(null);
  const status = usePlayer((s) => s.status);
  const deck = usePlayer((s) => s.deck);
  const nowPlaying = usePlayer((s) => s.nowPlaying);
  const seek = usePlayer((s) => s.seek);
  const [dragging, setDragging] = useState<number | null>(null);

  useEffect(() => {
    const audio = getAudio();
    const element = bar.current;
    if (!element || (!audio && !nowPlaying)) return;
    let frame = 0;
    let lastElapsed = '';
    let lastRemaining = '';
    const draw = () => {
      const duration =
        audio && Number.isFinite(audio.duration) && audio.duration > 0 ? audio.duration : (nowPlaying?.durationSec ?? 0);
      const head = getPlayhead();
      const paused = head?.paused ?? audio?.paused ?? true;
      const time = dragging !== null && duration > 0 ? dragging * duration : (head?.sec ?? audio?.currentTime ?? 0);
      const progress = Math.min(1, Math.max(0, duration > 0 ? time / duration : 0));
      element.style.transform = `scaleX(${progress})`;
      const nextElapsed = clock(time);
      if (elapsed.current && nextElapsed !== lastElapsed) {
        lastElapsed = nextElapsed;
        elapsed.current.textContent = nextElapsed;
      }
      const nextRemaining = `-${clock((duration || 0) - time)}`;
      if (remaining.current && nextRemaining !== lastRemaining) {
        lastRemaining = nextRemaining;
        remaining.current.textContent = nextRemaining;
      }
      if (!pausedByHost && (audio || head) && (!paused || dragging !== null)) {
        frame = requestAnimationFrame(draw);
      }
    };
    draw();
    if (pausedByHost || !audio) return () => cancelAnimationFrame(frame);
    const onSeeked = () => {
      cancelAnimationFrame(frame);
      draw();
    };
    audio.addEventListener('seeked', onSeeked);
    return () => {
      cancelAnimationFrame(frame);
      audio.removeEventListener('seeked', onSeeked);
    };
  }, [status, deck, dragging, pausedByHost, nowPlaying?.videoId, nowPlaying?.durationSec]);

  const fractionAt = (event: React.PointerEvent<HTMLElement>) => {
    const rect = event.currentTarget.getBoundingClientRect();
    return Math.min(1, Math.max(0, (event.clientX - rect.left) / rect.width));
  };

  const handlers = {
    onPointerDown: (e: React.PointerEvent<HTMLElement>) => {
      if (!getAudio() && !usePlayer.getState().nowPlaying?.durationSec) return;
      e.currentTarget.setPointerCapture(e.pointerId);
      setDragging(fractionAt(e));
    },
    onPointerMove: (e: React.PointerEvent<HTMLElement>) => {
      if (dragging !== null) setDragging(fractionAt(e));
    },
    onPointerUp: (e: React.PointerEvent<HTMLElement>) => {
      if (dragging === null) return;
      const audio = getAudio();
      const duration =
        audio && Number.isFinite(audio.duration) && audio.duration > 0
          ? audio.duration
          : (usePlayer.getState().nowPlaying?.durationSec ?? 0);
      if (duration > 0) seek(fractionAt(e) * duration);
      setDragging(null);
    },
    onPointerCancel: () => setDragging(null),
  };

  return { bar, elapsed, remaining, dragging: dragging !== null, handlers };
}
