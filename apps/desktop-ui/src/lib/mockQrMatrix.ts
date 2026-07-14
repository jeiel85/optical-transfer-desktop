/**
 * Deterministic placeholder bit-matrix generator for the QR-shaped sample
 * visuals in this scaffold. This is NOT a real QR encoder — actual symbol
 * encoding is otx-codec-qr's responsibility (a Rust crate; out of scope for
 * this frontend per docs/14_CODING_STANDARDS.md #3, "Do not implement...
 * camera decoding in the frontend", which extends to not reimplementing
 * encoding either). It exists purely so the QR transmit area renders
 * representative sample content instead of a blank box, with three
 * finder-pattern-like corner squares for visual plausibility. Same `seed` and
 * `dimension` always produce the same matrix (no per-render flicker).
 */

function seededXorshift32(seedText: string): () => number {
  let hash = 0;
  for (let i = 0; i < seedText.length; i += 1) {
    hash = (Math.imul(hash, 31) + seedText.charCodeAt(i)) >>> 0;
  }
  let state = hash || 1;
  return (): number => {
    state ^= state << 13;
    state >>>= 0;
    state ^= state >>> 17;
    state ^= state << 5;
    state >>>= 0;
    return state;
  };
}

function paintFinderPattern(matrix: boolean[][], top: number, left: number): void {
  for (let row = 0; row < 7; row += 1) {
    const targetRow = matrix[top + row];
    if (!targetRow) {
      continue;
    }
    for (let col = 0; col < 7; col += 1) {
      const isBorder = row === 0 || row === 6 || col === 0 || col === 6;
      const isCore = row >= 2 && row <= 4 && col >= 2 && col <= 4;
      targetRow[left + col] = isBorder || isCore;
    }
  }
}

/** Generates a `dimension x dimension` boolean matrix (true = dark module). */
export function generateMockQrMatrix(seed: string, dimension: number): boolean[][] {
  const next = seededXorshift32(seed);
  const matrix: boolean[][] = [];
  for (let row = 0; row < dimension; row += 1) {
    const cols: boolean[] = [];
    for (let col = 0; col < dimension; col += 1) {
      cols.push((next() & 1) === 1);
    }
    matrix.push(cols);
  }

  if (dimension >= 7) {
    paintFinderPattern(matrix, 0, 0);
    paintFinderPattern(matrix, 0, dimension - 7);
    paintFinderPattern(matrix, dimension - 7, 0);
  }

  return matrix;
}
