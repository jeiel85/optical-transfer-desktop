import { ActionBar } from '../components/layout/ActionBar';
import { TransferRow } from '../components/transfer/TransferRow';
import { useI18n } from '../i18n/useI18n';
import { endSession, isActionPending, setScaffoldScreen, useAppState } from '../store/appStore';
import { formatDurationClock } from '../lib/format';

/** docs/07 §3.4 Session home. */
export function SessionHomeScreen() {
  const { t } = useI18n();
  const { session, transfers, incomingBatch } = useAppState();
  const endSessionPending = isActionPending('end-session');

  return (
    <section className="otx-screen otx-session-home-screen" aria-labelledby="session-home-heading">
      <h1 id="session-home-heading" className="visually-hidden">
        {t('devNav.option.sessionHome')}
      </h1>

      <div className="otx-session-home-screen__summary">
        <span className="otx-badge otx-badge--peer">{session.peerLabel}</span>
        <span className="otx-badge otx-badge--verified">
          {t('sessionHome.verifiedBadge')}
        </span>
        <span className="otx-badge otx-badge--link-quality">
          {t('transfer.linkStatusLabel', { quality: t(`linkQuality.${session.linkQuality}`) })}
        </span>
        <span className="otx-session-home-screen__timer">
          {t('sessionHome.sessionTimeLabel')}: {formatDurationClock(session.sessionElapsedSeconds)}
        </span>
      </div>

      {incomingBatch.files.length > 0 ? (
        <section className="otx-panel" aria-labelledby="incoming-offers-heading">
          <h2 id="incoming-offers-heading">{t('sessionHome.incomingOffersTitle')}</h2>
          <p>
            {t('incomingBatch.fromLabel')}: {incomingBatch.senderLabel} —{' '}
            {t('devNav.option.incomingBatchReview')}: {incomingBatch.files.length}
          </p>
          <button
            type="button"
            className="otx-button otx-button--secondary"
            onClick={() => setScaffoldScreen('incoming_batch_review')}
          >
            {t('devNav.option.incomingBatchReview')}
          </button>
        </section>
      ) : (
        <p>{t('sessionHome.noIncomingOffers')}</p>
      )}

      <section className="otx-panel" aria-labelledby="current-transfers-heading">
        <h2 id="current-transfers-heading">{t('sessionHome.currentTransfersTitle')}</h2>
        {transfers.length > 0 ? (
          <>
            <ul className="otx-transfer-list">
              {transfers.map((transfer) => (
                <TransferRow key={transfer.transferId} transfer={transfer} />
              ))}
            </ul>
            <button
              type="button"
              className="otx-button otx-button--link"
              onClick={() => setScaffoldScreen('transfer')}
            >
              {t('devNav.option.transfer')}
            </button>
          </>
        ) : (
          <p>{t('sessionHome.noActiveTransfers')}</p>
        )}
      </section>

      <ActionBar
        primary={
          <button type="button" className="otx-button otx-button--primary">
            {t('sessionHome.addFiles')}
          </button>
        }
        secondary={
          <button
            type="button"
            className="otx-button otx-button--danger-ghost"
            disabled={endSessionPending}
            onClick={() => endSession()}
          >
            {t('sessionHome.endSession')}
          </button>
        }
        diagnostics={
          <button
            type="button"
            className="otx-button otx-button--link"
            onClick={() => setScaffoldScreen('settings')}
          >
            {t('common.diagnostics')}
          </button>
        }
      />
    </section>
  );
}
