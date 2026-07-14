import { useEffect, useState } from 'react';
import { ActionBar } from '../components/layout/ActionBar';
import { announce } from '../hooks/useLiveAnnouncer';
import { useI18n } from '../i18n/useI18n';
import type { MessageKey } from '../i18n/messages';
import { formatDurationClock } from '../lib/format';
import { endSession, isActionPending, useAppState } from '../store/appStore';

const TIP_KEYS: readonly MessageKey[] = [
  'linkInterruption.tip.keepVisible',
  'linkInterruption.tip.checkShutter',
  'linkInterruption.tip.avoidMoving',
];

/** docs/07 §3.7 Link interruption: an overlay that never discards transfer state. */
export function LinkInterruptionScreen() {
  const { t } = useI18n();
  const { session } = useAppState();
  const [remainingSeconds, setRemainingSeconds] = useState(
    session.interruptionGraceSecondsRemaining,
  );
  // "Adjusting state when a prop changes" during render (React-recommended
  // pattern), not in an effect: a fresh interruption snapshot resets the
  // countdown without an extra render pass or a lint violation for calling
  // setState synchronously inside an effect body.
  const [lastSeenGraceSeconds, setLastSeenGraceSeconds] = useState(
    session.interruptionGraceSecondsRemaining,
  );
  if (session.interruptionGraceSecondsRemaining !== lastSeenGraceSeconds) {
    setLastSeenGraceSeconds(session.interruptionGraceSecondsRemaining);
    setRemainingSeconds(session.interruptionGraceSecondsRemaining);
  }
  const endSessionPending = isActionPending('end-session');

  useEffect(() => {
    announce(
      t('linkInterruption.body', { seconds: session.secondsSinceLastValidFrame }),
    );
  }, [session.secondsSinceLastValidFrame, t]);

  useEffect(() => {
    const intervalHandle = window.setInterval(() => {
      setRemainingSeconds((previous) => Math.max(0, previous - 1));
    }, 1000);
    return () => window.clearInterval(intervalHandle);
  }, []);

  return (
    <section
      className="otx-screen otx-overlay otx-link-interruption-screen"
      aria-labelledby="link-interruption-heading"
      role="alertdialog"
      aria-describedby="link-interruption-body"
    >
      <h1 id="link-interruption-heading">{t('linkInterruption.title')}</h1>
      <p id="link-interruption-body">
        {t('linkInterruption.body', { seconds: session.secondsSinceLastValidFrame })}
      </p>
      <ul className="otx-link-interruption-screen__tips">
        {TIP_KEYS.map((key) => (
          <li key={key}>{t(key)}</li>
        ))}
      </ul>
      <p className="otx-link-interruption-screen__remaining">
        {t('linkInterruption.remainingTime', { time: formatDurationClock(remainingSeconds) })}
      </p>
      <ActionBar
        primary={
          <button
            type="button"
            className="otx-button otx-button--danger-ghost"
            disabled={endSessionPending}
            onClick={() => endSession()}
          >
            {t('linkInterruption.endSession')}
          </button>
        }
      />
    </section>
  );
}
