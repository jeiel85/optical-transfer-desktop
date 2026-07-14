import { useState } from 'react';
import { ActionBar } from '../components/layout/ActionBar';
import { TransferRow } from '../components/transfer/TransferRow';
import { useI18n } from '../i18n/useI18n';
import { verifiedPercent } from '../lib/format';
import { setScaffoldScreen, useAppState } from '../store/appStore';

/** docs/07 §3.6 Transfer view. */
export function TransferViewScreen() {
  const { t } = useI18n();
  const { session, transfers } = useAppState();
  const [detailsExpanded, setDetailsExpanded] = useState(false);

  const aggregateTotalBytes = transfers.reduce((sum, transfer) => sum + transfer.totalBytes, 0);
  const aggregateVerifiedBytes = transfers.reduce(
    (sum, transfer) => sum + transfer.verifiedBytes,
    0,
  );
  const aggregatePercent = verifiedPercent(aggregateVerifiedBytes, aggregateTotalBytes);

  return (
    <section className="otx-screen otx-transfer-screen" aria-labelledby="transfer-heading">
      <h1 id="transfer-heading" className="visually-hidden">
        {t('devNav.option.transfer')}
      </h1>

      <section className="otx-panel" aria-labelledby="link-panel-heading">
        <h2 id="link-panel-heading">
          {t('transfer.linkStatusLabel', { quality: t(`linkQuality.${session.linkQuality}`) })}
        </h2>
        {session.linkQuality !== 'good' ? (
          <p role="alert">{t('transfer.calibrationSuggestion')}</p>
        ) : null}
        <p>
          {t('transfer.overallProgressLabel')}: {t('transfer.percentLabel', { percent: aggregatePercent })}
        </p>
        <button
          type="button"
          className="otx-button otx-button--link"
          aria-expanded={detailsExpanded}
          onClick={() => setDetailsExpanded((expanded) => !expanded)}
        >
          {detailsExpanded ? t('common.hideDetails') : t('transfer.expandDetails')}
        </button>
        {detailsExpanded ? (
          <dl className="otx-definition-list">
            <div>
              <dt>{t('transfer.qrProfileLabel')}</dt>
              <dd>{t('settings.advanced.compatibilityProfileOption.performance_mode')}</dd>
            </div>
            <div>
              <dt>{t('transfer.fpsLabel')}</dt>
              <dd>24</dd>
            </div>
          </dl>
        ) : null}
      </section>

      <ul className="otx-transfer-list">
        {transfers.map((transfer) => (
          <TransferRow key={transfer.transferId} transfer={transfer} />
        ))}
      </ul>

      <ActionBar
        secondary={
          <button
            type="button"
            className="otx-button otx-button--secondary"
            onClick={() => setScaffoldScreen('session_home')}
          >
            {t('common.back')}
          </button>
        }
      />
    </section>
  );
}
