import { useEffect, useRef } from 'react';
import { computeQrCanvasSizing } from '../../lib/qrCanvasSizing';
import { generateMockQrMatrix } from '../../lib/mockQrMatrix';

export interface QrCanvasProps {
  /** Identifies the current symbol/presentation token; changing it repaints. */
  readonly seed: string;
  readonly matrixDimension?: number;
  readonly minModulePx?: number;
  readonly logicalSizePx?: number;
  /** Accessible name; the canvas is functional content, not decoration (docs/07 §1). */
  readonly label: string;
  /** Called once the profile-minimum module size cannot be met, per docs/07 §6 step 3
   * ("reject presentation locally ... and request a profile downgrade"). */
  readonly onRejected?: (reason: 'below_minimum_module_px') => void;
}

/**
 * Renders a QR-shaped symbol following docs/07_UI_UX_SPECIFICATION.md §6:
 * the backing store is sized to an exact integer multiple of the module
 * size (via the pure `computeQrCanvasSizing`), smoothing is disabled, and no
 * CSS scaling is applied on top of the bitmap. Module content itself is a
 * deterministic placeholder pattern (see mockQrMatrix.ts) standing in for a
 * real encoded symbol, since there is no backend to supply one yet.
 */
export function QrCanvas({
  seed,
  matrixDimension = 33,
  minModulePx = 3,
  logicalSizePx = 320,
  label,
  onRejected,
}: QrCanvasProps) {
  const canvasRef = useRef<HTMLCanvasElement | null>(null);

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) {
      return;
    }

    const devicePixelRatio =
      typeof window === 'undefined' ? 1 : (window.devicePixelRatio || 1);

    const sizing = computeQrCanvasSizing({
      logicalSizePx,
      devicePixelRatio,
      matrixDimension,
      minModulePx,
    });

    if (!sizing.accepted) {
      onRejected?.(sizing.reason);
      return;
    }

    // Exact-size backing store (docs/07 §6 step 4); style size matches it 1:1
    // at the current device pixel ratio so the browser never CSS-scales the
    // already integer-scaled bitmap (step 5 "without CSS scaling").
    canvas.width = sizing.backingPixelSize;
    canvas.height = sizing.backingPixelSize;
    canvas.style.width = `${sizing.logicalRenderSizePx}px`;
    canvas.style.height = `${sizing.logicalRenderSizePx}px`;

    const context = canvas.getContext('2d');
    if (!context) {
      return;
    }
    context.imageSmoothingEnabled = false;

    const matrix = generateMockQrMatrix(seed, matrixDimension);

    // The QR area retains pure black/white contrast regardless of app theme
    // (docs/07 §5) — decode quality must never depend on light/dark mode.
    context.fillStyle = '#ffffff';
    context.fillRect(0, 0, canvas.width, canvas.height);
    context.fillStyle = '#000000';
    for (let row = 0; row < matrixDimension; row += 1) {
      const matrixRow = matrix[row];
      if (!matrixRow) {
        continue;
      }
      for (let col = 0; col < matrixDimension; col += 1) {
        if (matrixRow[col]) {
          context.fillRect(
            col * sizing.modulePx,
            row * sizing.modulePx,
            sizing.modulePx,
            sizing.modulePx,
          );
        }
      }
    }

    const frameHandle = window.requestAnimationFrame(() => {
      // docs/07 §6 step 6: acknowledge the presentation token to Rust once
      // painted. No IPC bridge exists yet, so this is the intended call site
      // for a future `otx.qr.presented` command/event.
    });
    return () => {
      if (frameHandle !== undefined) {
        window.cancelAnimationFrame(frameHandle);
      }
    };
  }, [seed, matrixDimension, minModulePx, logicalSizePx, onRejected]);

  return (
    <canvas
      ref={canvasRef}
      role="img"
      aria-label={label}
      className="otx-qr-canvas"
      data-otx-seed={seed}
    />
  );
}
