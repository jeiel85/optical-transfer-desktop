import { useI18n } from '../../i18n/useI18n';
import { formatByteRate, formatBytes, formatDurationRough, verifiedPercent } from '../../lib/format';
import { cancelTransfer, isActionPending, pauseTransfer, resumeTransfer } from '../../store/appStore';
import type { TransferSnapshot } from '../../types/domain';
import { TransferProgressBar } from './TransferProgressBar';

export interface TransferRowProps {
  readonly transfer: TransferSnapshot;
}

/** Per-stream row, matching the docs/07 §3.6 layout:
 * filename / "Verified X of Y   NN%" / "rate verified   ETA t" / actions. */
export function TransferRow({ transfer }: TransferRowProps) {
  const { t } = useI18n();
  const percent = verifiedPercent(transfer.verifiedBytes, transfer.totalBytes);
  const etaText = formatDurationRough(transfer.etaSeconds);
  const isPaused = transfer.state === 'paused';
  const isFinalizing = transfer.state === 'finalizing';
  const isCompleted = transfer.state === 'completed';
  const pauseResumePending =
    isActionPending(`pause-${transfer.transferId}`) ||
    isActionPending(`resume-${transfer.transferId}`);
  const cancelPending = isActionPending(`cancel-${transfer.transferId}`);

  return (
    <li className="otx-transfer-row">
      <div className="otx-transfer-row__heading">
        <span className="otx-transfer-row__filename">{transfer.fileName}</span>
        <span className="otx-transfer-row__direction">
          {t(`transfer.direction.${transfer.direction}`)}
        </span>
      </div>
      <TransferProgressBar
        totalBytes={transfer.totalBytes}
        receivedUnverifiedBytes={transfer.receivedUnverifiedBytes}
        verifiedBytes={transfer.verifiedBytes}
        finalizing={isFinalizing}
      />
      <div className="otx-transfer-row__stats">
        <span>
          {t('transfer.verifiedProgress', {
            verified: formatBytes(transfer.verifiedBytes),
            total: formatBytes(transfer.totalBytes),
          })}
        </span>
        <span>{t('transfer.percentLabel', { percent })}</span>
      </div>
      <div className="otx-transfer-row__stats">
        <span>{t('transfer.rateLabel', { rate: formatByteRate(transfer.verifiedBytesPerSecond) })}</span>
        <span>{etaText ? t('transfer.etaLabel', { eta: etaText }) : t('transfer.etaUnknown')}</span>
      </div>
      <div className="otx-transfer-row__actions">
        <button
          type="button"
          className="otx-button otx-button--secondary"
          disabled={pauseResumePending || isFinalizing || isCompleted}
          onClick={() => {
            if (isPaused) {
              resumeTransfer(transfer.transferId);
            } else {
              pauseTransfer(transfer.transferId);
            }
          }}
        >
          {isPaused ? t('transfer.resume') : t('transfer.pause')}
        </button>
        <button
          type="button"
          className="otx-button otx-button--danger-ghost"
          disabled={cancelPending || isCompleted}
          onClick={() => cancelTransfer(transfer.transferId)}
        >
          {t('transfer.cancel')}
        </button>
      </div>
    </li>
  );
}
