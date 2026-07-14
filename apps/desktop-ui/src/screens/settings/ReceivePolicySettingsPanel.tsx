import { useI18n } from '../../i18n/useI18n';
import { updateReceivePolicySettings, useAppState } from '../../store/appStore';
import type { ReceivePolicyMode } from '../../types/domain';

/** docs/07 §4 Receive policy settings. */
export function ReceivePolicySettingsPanel() {
  const { t } = useI18n();
  const { settings } = useAppState();
  const mode = settings.receivePolicy.mode;

  function setMode(next: ReceivePolicyMode): void {
    updateReceivePolicySettings({ mode: next });
  }

  return (
    <section aria-labelledby="settings-receive-policy-heading">
      <h2 id="settings-receive-policy-heading">{t('settings.receivePolicy.title')}</h2>
      <fieldset>
        <legend className="visually-hidden">{t('settings.receivePolicy.title')}</legend>
        <div className="otx-form-field otx-form-field--checkbox">
          <input
            id="receive-policy-always-ask"
            type="radio"
            name="receive-policy"
            checked={mode === 'always_ask'}
            onChange={() => setMode('always_ask')}
          />
          <label htmlFor="receive-policy-always-ask">{t('settings.receivePolicy.alwaysAsk')}</label>
        </div>
        <div className="otx-form-field otx-form-field--checkbox">
          <input
            id="receive-policy-reject-all"
            type="radio"
            name="receive-policy"
            checked={mode === 'reject_all'}
            onChange={() => setMode('reject_all')}
          />
          <label htmlFor="receive-policy-reject-all">{t('settings.receivePolicy.rejectAll')}</label>
        </div>
      </fieldset>
      <p className="otx-settings-notice">{t('settings.receivePolicy.trustedDevicesComingSoon')}</p>
    </section>
  );
}
