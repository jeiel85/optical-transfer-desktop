import { describe, expect, it } from 'vitest';
import { computeQrCanvasSizing } from './qrCanvasSizing';

describe('computeQrCanvasSizing', () => {
  it('accepts an exact integer fit with no wasted backing pixels', () => {
    const result = computeQrCanvasSizing({
      logicalSizePx: 400,
      devicePixelRatio: 1,
      matrixDimension: 25,
      minModulePx: 4,
    });

    expect(result).toEqual({
      accepted: true,
      modulePx: 16,
      backingPixelSize: 400,
      logicalRenderSizePx: 400,
    });
  });

  it('accounts for device pixel ratio when computing the backing square', () => {
    const result = computeQrCanvasSizing({
      logicalSizePx: 300,
      devicePixelRatio: 2,
      matrixDimension: 29,
      minModulePx: 4,
    });

    expect(result).toEqual({
      accepted: true,
      modulePx: 20,
      backingPixelSize: 580,
      logicalRenderSizePx: 290,
    });
  });

  it('downscales to the nearest integer module size when the fit is not exact', () => {
    const result = computeQrCanvasSizing({
      logicalSizePx: 410,
      devicePixelRatio: 1,
      matrixDimension: 33,
      minModulePx: 4,
    });

    // floor(410 / 33) = 12, so the backing store must be 396, not 410.
    expect(result.accepted).toBe(true);
    if (result.accepted) {
      expect(result.modulePx).toBe(12);
      expect(result.backingPixelSize).toBe(396);
      expect(result.backingPixelSize).toBeLessThan(410);
    }
  });

  it('rejects and signals a profile downgrade when module_px falls below the minimum', () => {
    const result = computeQrCanvasSizing({
      logicalSizePx: 100,
      devicePixelRatio: 1,
      matrixDimension: 177,
      minModulePx: 2,
    });

    expect(result.accepted).toBe(false);
    if (!result.accepted) {
      expect(result.reason).toBe('below_minimum_module_px');
      expect(result.modulePx).toBe(0);
      expect(result.minModulePx).toBe(2);
    }
  });

  it('rejects right at the boundary when module_px equals one below the minimum', () => {
    // backingSquare = 99, matrixDimension = 33 -> modulePx = 3, minModulePx = 4.
    const result = computeQrCanvasSizing({
      logicalSizePx: 99,
      devicePixelRatio: 1,
      matrixDimension: 33,
      minModulePx: 4,
    });

    expect(result.accepted).toBe(false);
  });

  it('accepts right at the boundary when module_px exactly equals the minimum', () => {
    // backingSquare = 132, matrixDimension = 33 -> modulePx = 4 === minModulePx.
    const result = computeQrCanvasSizing({
      logicalSizePx: 132,
      devicePixelRatio: 1,
      matrixDimension: 33,
      minModulePx: 4,
    });

    expect(result.accepted).toBe(true);
  });

  it('never throws and normalizes degenerate input to a rejection', () => {
    expect(() =>
      computeQrCanvasSizing({
        logicalSizePx: 0,
        devicePixelRatio: 1,
        matrixDimension: 25,
        minModulePx: 4,
      }),
    ).not.toThrow();

    const result = computeQrCanvasSizing({
      logicalSizePx: Number.NaN,
      devicePixelRatio: 1,
      matrixDimension: 25,
      minModulePx: 4,
    });
    expect(result.accepted).toBe(false);
  });
});
