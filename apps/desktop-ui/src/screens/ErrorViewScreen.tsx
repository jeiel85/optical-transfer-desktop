import { ActionBar } from '../components/layout/ActionBar';
import { useI18n } from '../i18n/useI18n';
import { mockPublicErrorCameraPermission, mockPublicErrorStorageFull } from '../mock/mockData';
import { applyPublicError, setScaffoldScreen, useAppState } from '../store/appStore';

const EXAMPLE_ERRORS = [mockPublicErrorStorageFull, mockPublicErrorCameraPermission];

/** docs/07 §3.9 Error view: stable title, plain-language explanation,
 * corrective action, correlation ID, and an optional diagnostics link. */
export function ErrorViewScreen() {
  const { t } = useI18n();
  const { error } = useAppState();

  function showNextExample(): void {
    const currentIndex = EXAMPLE_ERRORS.findIndex((candidate) => candidate.code === error.code);
    const next = EXAMPLE_ERRORS[(currentIndex + 1) % EXAMPLE_ERRORS.length];
    if (next) {
      applyPublicError(next);
    }
  }

  return (
    <section className="otx-screen otx-error-screen" aria-labelledby="error-heading" role="alert">
      <h1 id="error-heading">{t(error.titleKey)}</h1>
      <p>{t(error.explanationKey)}</p>
      <p>{t(error.correctiveActionKey)}</p>
      <p className="otx-error-screen__code">{t('errorView.errorLabel', { code: error.code })}</p>
      <p className="otx-error-screen__correlation">
        {t('errorView.correlationLabel', { id: error.correlationId })}
      </p>
      <ActionBar
        primary={
          error.diagnosticsAvailable ? (
            <button
              type="button"
              className="otx-button otx-button--secondary"
              onClick={() => setScaffoldScreen('settings')}
            >
              {t('errorView.diagnosticsLink')}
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
        diagnostics={
          <button type="button" className="otx-button otx-button--link" onClick={showNextExample}>
            {t('devNav.advanceStatus')}
          </button>
        }
      />
    </section>
  );
}
