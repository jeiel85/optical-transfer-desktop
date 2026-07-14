import { useState } from 'react';
import { useI18n } from '../../i18n/useI18n';
import { mockCameraDevices } from '../../mock/mockData';
import { updateCameraSettings, useAppState } from '../../store/appStore';

type CompatibilityTestStatus = 'idle' | 'running' | 'passed';

const COMPATIBILITY_TEST_DELAY_MS = 600;

/** docs/07 §4 Camera settings. */
export function CameraSettingsPanel() {
  const { t } = useI18n();
  const { settings } = useAppState();
  const camera = settings.camera;
  const [testStatus, setTestStatus] = useState<CompatibilityTestStatus>('idle');

  function runCompatibilityTest(): void {
    if (testStatus === 'running') {
      return;
    }
    setTestStatus('running');
    window.setTimeout(() => setTestStatus('passed'), COMPATIBILITY_TEST_DELAY_MS);
  }

  return (
    <section aria-labelledby="settings-camera-heading">
      <h2 id="settings-camera-heading">{t('settings.camera.title')}</h2>

      <div className="otx-form-field">
        <label htmlFor="camera-device">{t('settings.camera.device')}</label>
        <select
          id="camera-device"
          value={camera.deviceId ?? ''}
          onChange={(event) => updateCameraSettings({ deviceId: event.target.value })}
        >
          {mockCameraDevices.map((device) => (
            <option key={device.id} value={device.id}>
              {device.label}
            </option>
          ))}
        </select>
      </div>

      <div className="otx-form-field">
        <label htmlFor="camera-resolution">{t('settings.camera.preferredResolution')}</label>
        <input
          id="camera-resolution"
          type="text"
          value={camera.preferredResolution}
          onChange={(event) =>
            updateCameraSettings({ preferredResolution: event.target.value })
          }
        />
      </div>

      <div className="otx-form-field">
        <label htmlFor="camera-frame-rate">{t('settings.camera.frameRate')}</label>
        <input
          id="camera-frame-rate"
          type="number"
          min={1}
          max={240}
          value={camera.preferredFrameRate}
          onChange={(event) =>
            updateCameraSettings({ preferredFrameRate: Number(event.target.value) })
          }
        />
      </div>

      <div className="otx-form-field otx-form-field--checkbox">
        <input
          id="camera-mirror-preview"
          type="checkbox"
          checked={camera.mirrorPreviewOnly}
          onChange={(event) => updateCameraSettings({ mirrorPreviewOnly: event.target.checked })}
        />
        <label htmlFor="camera-mirror-preview">{t('settings.camera.mirrorPreviewOnly')}</label>
      </div>
      <p className="otx-settings-notice">{t('settings.camera.mirrorPreviewNotice')}</p>

      <div className="otx-form-field otx-form-field--checkbox">
        <input
          id="camera-autofocus"
          type="checkbox"
          checked={camera.autofocusEnabled}
          onChange={(event) => updateCameraSettings({ autofocusEnabled: event.target.checked })}
        />
        <label htmlFor="camera-autofocus">{t('settings.camera.autofocus')}</label>
      </div>

      <div className="otx-form-field otx-form-field--checkbox">
        <input
          id="camera-auto-exposure"
          type="checkbox"
          checked={camera.autoExposureEnabled}
          onChange={(event) =>
            updateCameraSettings({ autoExposureEnabled: event.target.checked })
          }
        />
        <label htmlFor="camera-auto-exposure">{t('settings.camera.autoExposure')}</label>
      </div>

      <button
        type="button"
        className="otx-button otx-button--secondary"
        disabled={testStatus === 'running'}
        onClick={runCompatibilityTest}
      >
        {t('settings.camera.runCompatibilityTest')}
      </button>
      {testStatus !== 'idle' ? (
        <p role="status">
          {testStatus === 'running'
            ? t('settings.camera.compatibilityTestRunning')
            : t('settings.camera.compatibilityTestPassed')}
        </p>
      ) : null}
    </section>
  );
}
