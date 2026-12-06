import { Minus, Square, X } from 'lucide-react';
import { desktop } from '@/desktop';
import { useCurrentPageTint } from '@/lib/usePageTint';

/**
 * Custom window controls for the frameless Electron desktop app.
 * Renders minimize, maximize and close buttons that follow the
 * app's colour scheme and active artwork/artist page tint
 * (`data-tint` tokens in tokens.css).
 *
 * On the web (no desktop API) or on macOS (which keeps its own
 * traffic-light controls in titleBarStyle: 'hidden'), nothing
 * renders.
 */
export function WindowControls() {
  const pageTint = useCurrentPageTint();
  if (!desktop?.windowControls) return null;
  // macOS uses its native traffic lights even with titleBarStyle:'hidden'.
  if (desktop.platform === 'darwin') return null;

  const controls = desktop.windowControls;

  const btn =
    'inline-grid size-11 place-items-center text-secondary transition-colors duration-150 hover:text-primary hover:bg-quinary';

  return (
    <div
      data-tauri-drag-region="false"
      className="fixed top-0 right-0 flex pointer-events-auto"
      data-tint={pageTint ? (pageTint.dark ? 'dark' : 'light') : undefined}
      style={
        {
          zIndex: 9999,
          WebkitAppRegion: 'no-drag',
          ...(pageTint ? { '--page-tint': pageTint.background } : {}),
        } as React.CSSProperties
      }
    >
      <button
        type="button"
        data-tauri-drag-region="false"
        className={btn}
        onClick={(e) => {
          e.stopPropagation();
          controls.minimize();
        }}
        aria-label="Minimize"
      >
        <Minus size={16} strokeWidth={1.5} />
      </button>
      <button
        type="button"
        data-tauri-drag-region="false"
        className={btn}
        onClick={(e) => {
          e.stopPropagation();
          controls.maximize();
        }}
        aria-label="Maximize"
      >
        <Square size={13} strokeWidth={1.5} />
      </button>
      <button
        type="button"
        data-tauri-drag-region="false"
        className="inline-grid size-11 place-items-center text-secondary transition-colors duration-150 hover:bg-red hover:text-white"
        onClick={(e) => {
          e.stopPropagation();
          controls.close();
        }}
        aria-label="Close"
      >
        <X size={16} strokeWidth={1.5} />
      </button>
    </div>
  );
}
