import { useMemo, useState } from 'react';
import { ActionBar } from '../components/layout/ActionBar';
import { useI18n } from '../i18n/useI18n';
import { formatBytes } from '../lib/format';
import {
  acceptIncomingBatch,
  isActionPending,
  rejectIncomingBatch,
  useAppState,
} from '../store/appStore';

/** docs/07 §3.5 Incoming batch review. */
export function IncomingBatchReviewScreen() {
  const { t, tPlural } = useI18n();
  const { incomingBatch } = useAppState();
  const [selected, setSelected] = useState<ReadonlySet<string>>(
    () => new Set(incomingBatch.files.map((file) => file.sanitizedFileName)),
  );

  const totalSizeBytes = useMemo(
    () => incomingBatch.files.reduce((sum, file) => sum + file.sizeBytes, 0),
    [incomingBatch.files],
  );

  const acceptSelectedPending = isActionPending('accept-batch-selected');
  const acceptAllPending = isActionPending('accept-batch-all');
  const rejectPending = isActionPending('reject-batch');

  function toggleFile(fileName: string): void {
    setSelected((previous) => {
      const next = new Set(previous);
      if (next.has(fileName)) {
        next.delete(fileName);
      } else {
        next.add(fileName);
      }
      return next;
    });
  }

  return (
    <section className="otx-screen otx-incoming-batch-screen" aria-labelledby="incoming-batch-heading">
      <h1 id="incoming-batch-heading">{t('incomingBatch.title')}</h1>
      <p className="otx-incoming-batch-screen__file-count">
        {tPlural('incomingBatch.fileCount', incomingBatch.files.length)}
      </p>

      <dl className="otx-definition-list">
        <div>
          <dt>{t('incomingBatch.fromLabel')}</dt>
          <dd>{incomingBatch.senderLabel}</dd>
        </div>
        <div>
          <dt>{t('incomingBatch.totalSizeLabel')}</dt>
          <dd>{formatBytes(totalSizeBytes)}</dd>
        </div>
        <div>
          <dt>{t('incomingBatch.destinationLabel')}</dt>
          <dd>{incomingBatch.destinationDirectory}</dd>
        </div>
        <div>
          <dt>{t('incomingBatch.collisionPolicyLabel')}</dt>
          <dd>{t(`collisionPolicy.${incomingBatch.collisionPolicy}`)}</dd>
        </div>
        <div>
          <dt>{t('incomingBatch.freeSpaceLabel')}</dt>
          <dd>{formatBytes(incomingBatch.availableFreeBytes)}</dd>
        </div>
      </dl>

      <fieldset>
        <legend>{tPlural('incomingBatch.fileCount', incomingBatch.files.length)}</legend>
        <ul className="otx-incoming-batch-screen__file-list">
          {incomingBatch.files.map((file) => {
            const inputId = `incoming-file-${file.sanitizedFileName}`;
            return (
              <li key={file.sanitizedFileName}>
                <input
                  id={inputId}
                  type="checkbox"
                  checked={selected.has(file.sanitizedFileName)}
                  onChange={() => toggleFile(file.sanitizedFileName)}
                />
                <label htmlFor={inputId}>
                  {file.sanitizedFileName} — {formatBytes(file.sizeBytes)}
                </label>
              </li>
            );
          })}
        </ul>
      </fieldset>

      <p className="otx-incoming-batch-screen__notice">{t('incomingBatch.noPreviewNotice')}</p>

      <ActionBar
        primary={
          <button
            type="button"
            className="otx-button otx-button--primary"
            disabled={selected.size === 0 || acceptSelectedPending}
            onClick={() => acceptIncomingBatch('selected')}
          >
            {t('incomingBatch.acceptSelected')}
          </button>
        }
        secondary={
          <>
            <button
              type="button"
              className="otx-button otx-button--secondary"
              disabled={acceptAllPending}
              onClick={() => acceptIncomingBatch('all')}
            >
              {t('incomingBatch.acceptAll')}
            </button>
            <button
              type="button"
              className="otx-button otx-button--danger-ghost"
              disabled={rejectPending}
              onClick={() => rejectIncomingBatch()}
            >
              {t('incomingBatch.reject')}
            </button>
          </>
        }
      />
    </section>
  );
}
