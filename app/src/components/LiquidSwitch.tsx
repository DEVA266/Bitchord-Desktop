import { useRef, useState } from 'react';

const TRACK_W = 50;
const TRACK_H = 28;
const REST_W = 24;
const PRESS_W = 28;
const KNOB_H = 24;
const PAD = 2;
const TRAVEL = TRACK_W - REST_W - PAD * 2; // 22px

interface LiquidSwitchProps {
  checked: boolean;
  onChange: (on: boolean) => void;
  disabled?: boolean;
}

/** Smooth Apple-style toggle switch with subtle horizontal press elongation and spring glide. */
export function LiquidSwitch({ checked, onChange, disabled = false }: LiquidSwitchProps) {
  const [holding, setHolding] = useState(false);
  const [dragRatio, setDragRatio] = useState<number | null>(null);
  const dragRef = useRef<{ startX: number; startRatio: number; moved: boolean } | null>(null);
  const suppressClickRef = useRef(false);

  const ratio = dragRatio !== null ? dragRatio : checked ? 1 : 0;
  const visualOn = dragRatio !== null ? dragRatio >= 0.5 : checked;

  const knobW = holding ? PRESS_W : REST_W;
  const maxTravel = TRACK_W - knobW - PAD * 2;
  const knobLeft = PAD + ratio * maxTravel;
  const knobTop = (TRACK_H - KNOB_H) / 2;

  return (
    <span
      className="relative inline-flex flex-none cursor-pointer touch-none select-none items-center [contain:layout_style]"
      style={{ width: TRACK_W, height: TRACK_H }}
      onPointerDown={(e) => {
        if (disabled || e.button !== 0) return;
        e.currentTarget.setPointerCapture(e.pointerId);
        setHolding(true);
        dragRef.current = { startX: e.clientX, startRatio: checked ? 1 : 0, moved: false };
      }}
      onPointerMove={(e) => {
        const drag = dragRef.current;
        if (!drag) return;
        const dx = e.clientX - drag.startX;
        if (!drag.moved && Math.abs(dx) < 3) return;
        drag.moved = true;
        setDragRatio(Math.max(0, Math.min(1, drag.startRatio + dx / TRAVEL)));
      }}
      onPointerUp={(e) => {
        const drag = dragRef.current;
        dragRef.current = null;
        if (e.currentTarget.hasPointerCapture(e.pointerId)) {
          e.currentTarget.releasePointerCapture(e.pointerId);
        }
        setHolding(false);
        if (drag?.moved) {
          suppressClickRef.current = true;
          const next = (dragRatio ?? (checked ? 1 : 0)) >= 0.5;
          setDragRatio(null);
          if (next !== checked) onChange(next);
        } else {
          setDragRatio(null);
        }
      }}
      onPointerCancel={() => {
        dragRef.current = null;
        setHolding(false);
        setDragRatio(null);
      }}
      onClick={(e) => {
        if (suppressClickRef.current) {
          suppressClickRef.current = false;
          e.preventDefault();
        }
      }}
    >
      <input
        type="checkbox"
        className="peer sr-only"
        checked={checked}
        disabled={disabled}
        onChange={(e) => {
          if (disabled) return;
          if (suppressClickRef.current) {
            suppressClickRef.current = false;
            return;
          }
          onChange(e.currentTarget.checked);
        }}
      />
      <span
        aria-hidden="true"
        className="absolute inset-0 rounded-pill transition-[background-color,box-shadow] duration-240 ease-[cubic-bezier(0.22,1,0.36,1)]"
        style={{
          backgroundColor: visualOn ? 'var(--systemGreen)' : 'var(--systemQuaternary)',
          boxShadow: visualOn
            ? 'inset 0 1px 2px rgba(0, 0, 0, 0.14)'
            : 'inset 0 1px 2px rgba(0, 0, 0, 0.2)',
        }}
      />
      <span
        aria-hidden="true"
        className="pointer-events-none absolute rounded-pill bg-white"
        style={{
          width: knobW,
          height: KNOB_H,
          top: knobTop,
          left: 0,
          transform: `translate3d(${knobLeft.toFixed(2)}px, 0, 0)`,
          boxShadow: holding
            ? '0 3px 10px rgba(0, 0, 0, 0.28), 0 0 1px rgba(0, 0, 0, 0.14)'
            : '0 2px 6px rgba(0, 0, 0, 0.22), 0 0 1px rgba(0, 0, 0, 0.12)',
          transition:
            dragRatio !== null
              ? 'width 180ms cubic-bezier(0.22, 1, 0.36, 1), box-shadow 180ms ease'
              : 'transform 260ms cubic-bezier(0.22, 1, 0.36, 1), width 200ms cubic-bezier(0.22, 1, 0.36, 1), box-shadow 200ms ease',
        }}
      />
    </span>
  );
}
