import { useState } from 'react';
import { ActionBar } from '../components/layout/ActionBar';
import { useI18n } from '../i18n/useI18n';
import { setScaffoldScreen, useAppState } from '../store/appStore';

/** docs/07 §3.8 Completion (both the "received" and "sent" variants). */
export function CompletionScreen() {
  const { t } = useI18n();
  const { completion } = useAppState();
  const [showDetails, setShowDetails] = useState(false);
  const isReceived = completion.direction === 'receiving';

  return (
    <section className="otx-screen otx-completion-screen" aria-labelledby="completion-heading">
      <h1 id="completion-heading">
        {isReceived ? t('completion.received.title') : t('completion.sent.title')}
      </h1>
      <p>
        {t('completion.fileNameLabel')}: {completion.fileName}
      </p>
      {isReceived && completion.destinationDirectory ? (
        <p>{t('completion.received.savedTo', { folder: completion.destinationDirectory })}</p>
      ) : null}
      {isReceived ? (
        <>
          <button
            type="button"
            className="otx-button otx-button--link"
            aria-expanded={showDetails}
            onClick={() => setShowDetails((expanded) => !expanded)}
          >
            {showDetails ? t('common.hideDetails') : t('common.viewDetails')}
          </button>
          {showDetails && completion.sha256Hex ? (
            <dl className="otx-definition-list">
              <div>
                <dt>{t('completion.received.sha256Label')}</dt>
                <dd className="otx-completion-screen__hash">{completion.sha256Hex}</dd>
              </div>
            </dl>
          ) : null}
          <p>{t('completion.received.noAutoLaunchNotice')}</p>
        </>
      ) : null}
      <ActionBar
        primary={
          isReceived ? (
            <button type="button" className="otx-button otx-button--primary">
              {t('common.openFolder')}
            </button>
          ) : null
        }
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
