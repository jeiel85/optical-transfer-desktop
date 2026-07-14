import type { ReactNode } from 'react';

export interface TwoColumnStageProps {
  readonly left: ReactNode;
  readonly right: ReactNode;
}

/**
 * The persistent "QR left / camera+status right" split from docs/07 §2's
 * main window diagram, used while a QR symbol may be on screen (alignment,
 * verification, active transfer). A CSS grid with `fr` tracks, not fixed
 * pixel widths, so long translated labels can grow into the row below
 * instead of overflowing (docs/07 §10).
 */
export function TwoColumnStage({ left, right }: TwoColumnStageProps) {
  return (
    <div className="otx-two-column-stage">
      <div className="otx-two-column-stage__left">{left}</div>
      <div className="otx-two-column-stage__right">{right}</div>
    </div>
  );
}
