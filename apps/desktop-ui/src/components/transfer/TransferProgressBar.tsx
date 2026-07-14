import { useI18n } from '../../i18n/useI18n';
import { verifiedPercent } from '../../lib/format';

export interface TransferProgressBarProps {
  readonly totalBytes: number;
  readonly receivedUnverifiedBytes: number;
  readonly verifiedBytes: number;
  readonly finalizing: boolean;
}

/**
 * Three-segment transfer progress (docs/07 §3.6): optically-received-but-
 * unverified, verified, and the final digest/commit step. Segments are
 * distinguished by shape/pattern and a text+symbol legend, not color alone
 * (docs/07 §5, "color is never the only indicator"). The headline percentage
 * is always the verified-bytes figure (docs/07 §3.6, "the main percentage
 * uses verified logical bytes").
 */
export function TransferProgressBar({
  totalBytes,
  receivedUnverifiedBytes,
  verifiedBytes,
  finalizing,
}: TransferProgressBarProps) {
  const { t } = useI18n();
  const verifiedPct = verifiedPercent(verifiedBytes, totalBytes);
  const receivedPct = verifiedPercent(Math.max(receivedUnverifiedBytes, verifiedBytes), totalBytes);
  const unverifiedSliverPct = Math.max(0, receivedPct - verifiedPct);

  return (
    <div className="otx-progress">
      <div
        className="otx-progress__track"
        role="progressbar"
        aria-valuemin={0}
        aria-valuemax={100}
        aria-valuenow={verifiedPct}
        aria-label={t('transfer.segment.verified')}
      >
        <span
          className="otx-progress__segment otx-progress__segment--verified"
          style={{ width: `${verifiedPct}%` }}
        />
        <span
          className="otx-progress__segment otx-progress__segment--received"
          style={{ width: `${unverifiedSliverPct}%` }}
        />
        {finalizing ? (
          <span className="otx-progress__segment otx-progress__segment--finalizing" />
        ) : null}
      </div>
      <ul className="otx-progress__legend">
        <li className="otx-progress__legend-item otx-progress__legend-item--verified">
          <span aria-hidden="true">■</span> {t('transfer.segment.verified')}
        </li>
        <li className="otx-progress__legend-item otx-progress__legend-item--received">
          <span aria-hidden="true">▨</span> {t('transfer.segment.receivedUnverified')}
        </li>
        {finalizing ? (
          <li className="otx-progress__legend-item otx-progress__legend-item--finalizing">
            <span aria-hidden="true">⋯</span> {t('transfer.segment.finalizing')}
          </li>
        ) : null}
      </ul>
    </div>
  );
}
