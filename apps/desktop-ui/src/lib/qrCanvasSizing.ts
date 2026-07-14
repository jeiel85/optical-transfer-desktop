/**
 * Pure DPI/scaling arithmetic for QR symbol presentation.
 *
 * Implements the algorithm from docs/07_UI_UX_SPECIFICATION.md §6 ("DPI and
 * scaling"), steps 1-4: derive the backing-pixel square from logical size and
 * device pixel ratio, find the largest integer module size that fits the
 * module-matrix dimension, and reject/signal a profile downgrade when that
 * module size falls below the active profile's minimum.
 *
 * Deliberately has no DOM/canvas dependency so it is unit-testable with plain
 * arithmetic (see qrCanvasSizing.test.ts). The React component that owns the
 * actual <canvas> element (steps 5-7: paint, disable smoothing, no CSS
 * scaling, rAF-gated presentation acknowledgement) is a separate module.
 */

export interface QrCanvasSizingInput {
  /** Available square area for the QR symbol, in logical (CSS) pixels. */
  readonly logicalSizePx: number;
  /** `window.devicePixelRatio` (or an injected test value) at presentation time. */
  readonly devicePixelRatio: number;
  /** Number of modules per side of the QR matrix for the current symbol version. */
  readonly matrixDimension: number;
  /** Minimum acceptable module size in backing pixels for the active compatibility profile. */
  readonly minModulePx: number;
}

export type QrCanvasSizingResult =
  | {
      readonly accepted: true;
      /** Largest integer pixels-per-module that fits the available backing square. */
      readonly modulePx: number;
      /** Exact canvas backing-store side length: matrixDimension * modulePx. */
      readonly backingPixelSize: number;
      /** Logical (CSS) side length the canvas element should be styled to, so the
       *  browser never rescales the already-integer-scaled bitmap. */
      readonly logicalRenderSizePx: number;
    }
  | {
      readonly accepted: false;
      readonly reason: 'below_minimum_module_px';
      /** The module size that would have resulted, for diagnostics. */
      readonly modulePx: number;
      readonly minModulePx: number;
    };

/**
 * Computes the exact-integer QR canvas sizing for one presentation.
 *
 * Invariants:
 * - `modulePx` is always `floor(backingSquarePx / matrixDimension)`, i.e. the
 *   largest integer that does not exceed the available backing square.
 * - When accepted, `backingPixelSize === matrixDimension * modulePx`, which is
 *   always `<= floor(logicalSizePx * devicePixelRatio)` (never upscaled beyond
 *   the available area).
 * - Never throws; degenerate inputs (non-finite, non-positive) are normalized
 *   to a rejection rather than propagating NaN/Infinity.
 */
export function computeQrCanvasSizing(
  input: QrCanvasSizingInput,
): QrCanvasSizingResult {
  const { logicalSizePx, devicePixelRatio, matrixDimension, minModulePx } = input;

  const isValidPositive = (value: number): boolean =>
    Number.isFinite(value) && value > 0;

  if (
    !isValidPositive(logicalSizePx) ||
    !isValidPositive(devicePixelRatio) ||
    !Number.isInteger(matrixDimension) ||
    matrixDimension <= 0 ||
    !Number.isInteger(minModulePx) ||
    minModulePx <= 0
  ) {
    return { accepted: false, reason: 'below_minimum_module_px', modulePx: 0, minModulePx };
  }

  const backingSquarePx = Math.floor(logicalSizePx * devicePixelRatio);
  const modulePx = Math.floor(backingSquarePx / matrixDimension);

  if (modulePx < minModulePx) {
    return { accepted: false, reason: 'below_minimum_module_px', modulePx, minModulePx };
  }

  const backingPixelSize = matrixDimension * modulePx;

  return {
    accepted: true,
    modulePx,
    backingPixelSize,
    logicalRenderSizePx: backingPixelSize / devicePixelRatio,
  };
}
