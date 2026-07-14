import { useMemo, useState } from 'react';
import { useI18n } from '../i18n/useI18n';
import { mockCameraDevices } from '../mock/mockData';
import { setScaffoldScreen } from '../store/appStore';
import type { MessageKey } from '../i18n/messages';

/** docs/07 §3.1 Welcome / setup. */
export function WelcomeScreen() {
  const { t } = useI18n();
  const [cameraId, setCameraId] = useState<string>(mockCameraDevices[0]?.id ?? '');
  const [destinationDirectory, setDestinationDirectory] = useState(
    'D:\\Users\\me\\Documents\\OTX Received',
  );

  const validationMessageKeys = useMemo<readonly MessageKey[]>(() => {
    const messages: MessageKey[] = [];
    if (mockCameraDevices.length === 0) {
      messages.push('welcome.validation.noCamera');
    } else if (cameraId === '') {
      messages.push('welcome.validation.noCamera');
    }
    if (destinationDirectory.trim() === '') {
      messages.push('welcome.validation.invalidDestination');
    }
    return messages;
  }, [cameraId, destinationDirectory]);

  const canStartPairing = validationMessageKeys.length === 0;

  return (
    <section className="otx-screen otx-welcome-screen" aria-labelledby="welcome-heading">
      <h1 id="welcome-heading">{t('welcome.title')}</h1>
      <p className="otx-welcome-screen__subtitle">{t('welcome.subtitle')}</p>

      <div className="otx-form-field">
        <label htmlFor="welcome-camera-select">{t('welcome.cameraLabel')}</label>
        {mockCameraDevices.length > 0 ? (
          <select
            id="welcome-camera-select"
            value={cameraId}
            onChange={(event) => setCameraId(event.target.value)}
          >
            {mockCameraDevices.map((device) => (
              <option key={device.id} value={device.id}>
                {device.label}
              </option>
            ))}
          </select>
        ) : (
          <p role="alert">{t('welcome.cameraPlaceholderNone')}</p>
        )}
      </div>

      <div className="otx-form-field">
        <label htmlFor="welcome-destination-input">{t('welcome.destinationLabel')}</label>
        <input
          id="welcome-destination-input"
          type="text"
          value={destinationDirectory}
          onChange={(event) => setDestinationDirectory(event.target.value)}
        />
      </div>

      {validationMessageKeys.length > 0 ? (
        <ul className="otx-welcome-screen__validation" role="alert">
          {validationMessageKeys.map((key) => (
            <li key={key}>{t(key)}</li>
          ))}
        </ul>
      ) : null}

      <div className="otx-welcome-screen__actions">
        <button
          type="button"
          className="otx-button otx-button--primary"
          disabled={!canStartPairing}
          onClick={() => setScaffoldScreen('alignment')}
        >
          {t('welcome.startPairing')}
        </button>
        <button
          type="button"
          className="otx-button otx-button--link"
          onClick={() => setScaffoldScreen('settings')}
        >
          {t('welcome.cameraDiagnosticsLink')}
        </button>
      </div>

      <p className="otx-welcome-screen__privacy">{t('welcome.privacyStatement')}</p>
    </section>
  );
}
