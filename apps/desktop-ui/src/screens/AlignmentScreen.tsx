import { useEffect, useState } from 'react';
import { CameraPreviewPane } from '../components/camera/CameraPreviewPane';
import { ActionBar } from '../components/layout/ActionBar';
import { TwoColumnStage } from '../components/layout/TwoColumnStage';
import { QrCanvas } from '../components/qr/QrCanvas';
import { announce } from '../hooks/useLiveAnnouncer';
import { useI18n } from '../i18n/useI18n';
import type { MessageKey } from '../i18n/messages';
import { setScaffoldScreen } from '../store/appStore';

const STATUS_SEQUENCE: readonly MessageKey[] = [
  'alignment.status.openingCamera',
  'alignment.status.showThisScreen',
  'alignment.status.lookingForPeer',
  'alignment.status.codeFoundMeasuring',
  'alignment.status.linkReady',
];

const GUIDANCE_KEYS: readonly MessageKey[] = [
  'alignment.guidance.moveCloser',
  'alignment.guidance.reduceGlare',
  'alignment.guidance.tooDark',
  'alignment.guidance.partlyOutsideView',
];

/** docs/07 §3.2 Alignment. */
export function AlignmentScreen() {
  const { t } = useI18n();
  const [statusIndex, setStatusIndex] = useState(2);
  const statusKey = STATUS_SEQUENCE[statusIndex] ?? STATUS_SEQUENCE[0];

  useEffect(() => {
    if (statusKey) {
      announce(t(statusKey));
    }
  }, [statusKey, t]);

  useEffect(() => {
    if (statusKey === 'alignment.status.linkReady') {
      setScaffoldScreen('verification');
    }
  }, [statusKey]);

  return (
    <section className="otx-screen otx-alignment-screen" aria-labelledby="alignment-heading">
      <h1 id="alignment-heading" className="visually-hidden">
        {t('devNav.option.alignment')}
      </h1>
      <TwoColumnStage
        left={<QrCanvas seed="hello-calibration-token" label={t('alignment.qrPanelLabel')} />}
        right={
          <div className="otx-alignment-screen__right">
            <CameraPreviewPane
              label={t('alignment.previewPanelLabel')}
              guideLabel={t('alignment.targetGuideLabel')}
            />
            <p className="otx-alignment-screen__status">{statusKey ? t(statusKey) : null}</p>
            <ul className="otx-alignment-screen__guidance">
              {GUIDANCE_KEYS.map((key) => (
                <li key={key}>{t(key)}</li>
              ))}
            </ul>
          </div>
        }
      />
      <ActionBar
        secondary={
          <button
            type="button"
            className="otx-button otx-button--secondary"
            onClick={() => setScaffoldScreen('welcome')}
          >
            {t('common.cancel')}
          </button>
        }
        primary={
          <button
            type="button"
            className="otx-button otx-button--primary"
            onClick={() =>
              setStatusIndex((index) => Math.min(index + 1, STATUS_SEQUENCE.length - 1))
            }
          >
            {t('devNav.advanceStatus')}
          </button>
        }
      />
    </section>
  );
}
