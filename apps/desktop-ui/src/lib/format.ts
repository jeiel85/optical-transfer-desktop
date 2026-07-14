/**
 * Pure display-formatting helpers shared by transfer/completion/link-interruption
 * screens. Kept separate from components so they stay trivially unit-testable.
 * Units follow docs/07_UI_UX_SPECIFICATION.md examples (binary KiB/MiB/GiB,
 * "verified" byte counts, rough "58 min" ETAs, and "1:53" mm:ss countdowns).
 */

const BINARY_UNITS = ['B', 'KiB', 'MiB', 'GiB', 'TiB'] as const;

/** Formats a byte count as e.g. "34.2 MiB" (one decimal place, binary units). */
export function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes < 0) {
    return '0 B';
  }
  if (bytes < 1024) {
    return `${Math.round(bytes)} B`;
  }
  let value = bytes;
  let unitIndex = 0;
  while (value >= 1024 && unitIndex < BINARY_UNITS.length - 1) {
    value /= 1024;
    unitIndex += 1;
  }
  const unit = BINARY_UNITS[unitIndex] ?? 'TiB';
  return `${value.toFixed(1)} ${unit}`;
}

/** Formats a transfer rate as e.g. "18.7 KiB/s". */
export function formatByteRate(bytesPerSecond: number): string {
  return `${formatBytes(bytesPerSecond)}/s`;
}

/** Formats a rough duration for ETAs, e.g. "58 min", "3 hr", "less than a minute". */
export function formatDurationRough(totalSeconds: number | null): string | null {
  if (totalSeconds === null || !Number.isFinite(totalSeconds) || totalSeconds < 0) {
    return null;
  }
  if (totalSeconds < 60) {
    return 'less than a minute';
  }
  const minutes = Math.round(totalSeconds / 60);
  if (minutes < 90) {
    return `${minutes} min`;
  }
  const hours = Math.round(minutes / 60);
  return `${hours} hr`;
}

/** Formats a short countdown as mm:ss, e.g. 113 -> "1:53". */
export function formatDurationClock(totalSeconds: number): string {
  const safeSeconds = Number.isFinite(totalSeconds) && totalSeconds > 0 ? totalSeconds : 0;
  const minutes = Math.floor(safeSeconds / 60);
  const seconds = Math.floor(safeSeconds % 60);
  return `${minutes}:${seconds.toString().padStart(2, '0')}`;
}

/** Verified-bytes percentage for the primary transfer progress figure. */
export function verifiedPercent(verifiedBytes: number, totalBytes: number): number {
  if (totalBytes <= 0) {
    return 0;
  }
  const percent = (verifiedBytes / totalBytes) * 100;
  return Math.max(0, Math.min(100, Math.round(percent)));
}
