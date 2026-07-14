import { describe, expect, it } from 'vitest';
import { generateMockQrMatrix } from './mockQrMatrix';

describe('generateMockQrMatrix', () => {
  it('is deterministic for a given seed and dimension', () => {
    const first = generateMockQrMatrix('hello-token-1', 33);
    const second = generateMockQrMatrix('hello-token-1', 33);
    expect(second).toEqual(first);
  });

  it('produces a different matrix for a different seed', () => {
    const a = generateMockQrMatrix('seed-a', 33);
    const b = generateMockQrMatrix('seed-b', 33);
    expect(a).not.toEqual(b);
  });

  it('returns a square matrix of the requested dimension', () => {
    const matrix = generateMockQrMatrix('seed', 25);
    expect(matrix).toHaveLength(25);
    for (const row of matrix) {
      expect(row).toHaveLength(25);
    }
  });

  it('paints solid finder-pattern borders in the three corners', () => {
    const matrix = generateMockQrMatrix('seed', 25);
    const topLeftRow = matrix[0];
    const bottomLeftRow = matrix[24 - 6];
    expect(topLeftRow?.slice(0, 7)).toEqual([true, true, true, true, true, true, true]);
    expect(bottomLeftRow?.slice(0, 7)).toEqual([true, true, true, true, true, true, true]);
  });
});
