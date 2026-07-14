import { describe, expect, it } from 'vitest';
import {
  formatByteRate,
  formatBytes,
  formatDurationClock,
  formatDurationRough,
  verifiedPercent,
} from './format';

describe('formatBytes', () => {
  it('renders sub-kibibyte counts as whole bytes', () => {
    expect(formatBytes(512)).toBe('512 B');
  });

  it('renders the docs/07 §3.6 example figures', () => {
    expect(formatBytes(100 * 1024 * 1024)).toBe('100.0 MiB');
    expect(formatBytes(34.2 * 1024 * 1024)).toBe('34.2 MiB');
  });

  it('never returns a negative or non-finite result', () => {
    expect(formatBytes(-5)).toBe('0 B');
    expect(formatBytes(Number.NaN)).toBe('0 B');
  });
});

describe('formatByteRate', () => {
  it('appends the per-second suffix', () => {
    expect(formatByteRate(18.7 * 1024)).toBe('18.7 KiB/s');
  });
});

describe('formatDurationRough', () => {
  it('matches the docs/07 §3.6 "ETA 58 min" example', () => {
    expect(formatDurationRough(58 * 60)).toBe('58 min');
  });

  it('returns null for an unknown ETA', () => {
    expect(formatDurationRough(null)).toBeNull();
  });
});

describe('formatDurationClock', () => {
  it('matches the docs/07 §3.7 "1:53" example', () => {
    expect(formatDurationClock(113)).toBe('1:53');
  });

  it('zero-pads seconds under 10', () => {
    expect(formatDurationClock(65)).toBe('1:05');
  });
});

describe('verifiedPercent', () => {
  it('matches the docs/07 §3.6 "34%" example', () => {
    expect(verifiedPercent(34.2 * 1024 * 1024, 100 * 1024 * 1024)).toBe(34);
  });

  it('clamps to 0-100 and guards a zero total', () => {
    expect(verifiedPercent(10, 0)).toBe(0);
    expect(verifiedPercent(-10, 100)).toBe(0);
  });
});
