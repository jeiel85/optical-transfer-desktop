// Link Quality Bar widget
import React from 'react';
import type { LinkMetricsDto } from '../types/ipc';

interface LinkQualityProps {
  metrics: LinkMetricsDto | null;
  showLabel?: boolean;
}

export function LinkQualityBars({ metrics, showLabel = true }: LinkQualityProps) {
  const score = metrics?.qualityScore ?? 0;
  const bars = 4;
  const filledBars = Math.round(score * bars);
  const quality = score > 0.7 ? 'good' : score > 0.35 ? 'active' : 'poor';

  return (
    <div style={{ display: 'flex', alignItems: 'center', gap: 6 }}>
      <div className="link-quality" aria-label={`Link quality: ${Math.round(score * 100)}%`}>
        {Array.from({ length: bars }, (_, i) => (
          <div
            key={i}
            className={`link-quality-bar ${i < filledBars ? quality : ''}`}
            style={{ height: `${6 + i * 3}px` }}
          />
        ))}
      </div>
      {showLabel && metrics && (
        <span className="text-secondary text-xs">
          {metrics.frameRateHz.toFixed(0)} fps
        </span>
      )}
    </div>
  );
}

// Session status badge
export function SessionStatusBadge({ state }: { state: string }) {
  const map: Record<string, [string, string]> = {
    Established:   ['badge-success', '●'],
    LinkDegraded:  ['badge-warning', '◐'],
    Suspended:     ['badge-warning', '⏸'],
    Closing:       ['badge-neutral', '○'],
    Idle:          ['badge-neutral', '○'],
  };
  const [cls, dot] = map[state] ?? ['badge-neutral', '○'];
  return (
    <span className={`badge ${cls}`}>
      {dot} {state}
    </span>
  );
}
