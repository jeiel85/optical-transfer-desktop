import { useEffect } from 'react';
import { VerificationCodeDisplay } from '../components/common/VerificationCodeDisplay';
import { ActionBar } from '../components/layout/ActionBar';
import { announce } from '../hooks/useLiveAnnouncer';
import { useI18n } from '../i18n/useI18n';
import type { MessageKey } from '../i18n/messages';
import {
  applyPeerVerificationConfirmed,
  confirmVerification,
  isActionPending,
  setScaffoldScreen,
  useAppState,
} from '../store/appStore';
import type { VerificationState } from '../types/domain';

const SECURITY_TEXT_KEY: Record<VerificationState, MessageKey> = {
  awaiting_local_confirmation: 'verification.securityText.awaitingLocalConfirmation',
  awaiting_peer_confirmation: 'verification.securityText.awaitingPeerConfirmation',
  verified: 'verification.securityText.verified',
};

const PEER_CONFIRMATION_SIMULATION_DELAY_MS = 1200;

/** docs/07 §3.3 Verification. */
export function VerificationScreen() {
  const { t } = useI18n();
  const { session } = useAppState();
  const securityTextKey = SECURITY_TEXT_KEY[session.verificationState];
  const confirmPending = isActionPending('confirm-verification');

  useEffect(() => {
    announce(t(securityTextKey));
  }, [securityTextKey, t]);

  useEffect(() => {
    if (session.verificationState !== 'awaiting_peer_confirmation') {
      return undefined;
    }
    // Stand-in for the peer's own confirmation event arriving over the (not
    // yet existing) IPC bridge.
    const handle = window.setTimeout(() => {
      applyPeerVerificationConfirmed();
    }, PEER_CONFIRMATION_SIMULATION_DELAY_MS);
    return () => window.clearTimeout(handle);
  }, [session.verificationState]);

  return (
    <section className="otx-screen otx-verification-screen" aria-labelledby="verification-heading">
      <h1 id="verification-heading">{t('verification.heading')}</h1>
      <VerificationCodeDisplay code={session.verificationCode} />
      <p className="otx-verification-screen__security-text">{t(securityTextKey)}</p>
      <ActionBar
        primary={
          <button
            type="button"
            className="otx-button otx-button--primary"
            disabled={session.verificationState !== 'awaiting_local_confirmation' || confirmPending}
            onClick={() => confirmVerification()}
          >
            {t('verification.codesMatch')}
          </button>
        }
        secondary={
          <button
            type="button"
            className="otx-button otx-button--secondary"
            onClick={() => setScaffoldScreen('welcome')}
          >
            {t('common.cancel')}
          </button>
        }
      />
    </section>
  );
}
