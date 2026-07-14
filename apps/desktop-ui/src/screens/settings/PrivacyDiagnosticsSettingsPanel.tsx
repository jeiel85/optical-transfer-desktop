import { useI18n } from '../../i18n/useI18n';
import { updatePrivacyDiagnosticsSettings, useAppState } from '../../store/appStore';
import type { LogLevel } from '../../types/domain';

const LOG_LEVELS: readonly LogLevel[] = ['error', 'warn', 'info', 'debug', 'trace'];

/** docs/07 §4 Privacy and diagnostics settings. */
export function PrivacyDiagnosticsSettingsPanel() {
  const { t } = useI18n();
  const { settings } = useAppState();
  const privacy = settings.privacyDiagnostics;

  return (
    <section aria-labelledby="settings-privacy-heading">
      <h2 id="settings-privacy-heading">{t('settings.privacy.title')}</h2>

      <div className="otx-form-field">
        <label htmlFor="privacy-log-level">{t('settings.privacy.logLevel')}</label>
        <select
          id="privacy-log-level"
          value={privacy.logLevel}
          onChange={(event) =>
            updatePrivacyDiagnosticsSettings({ logLevel: event.target.value as LogLevel })
          }
        >
          {LOG_LEVELS.map((level) => (
            <option key={level} value={level}>
              {level}
            </option>
          ))}
        </select>
      </div>

      <div className="otx-form-field">
        <label htmlFor="privacy-log-retention">{t('settings.privacy.logRetentionDays')}</label>
        <input
          id="privacy-log-retention"
          type="number"
          min={1}
          max={365}
          value={privacy.logRetentionDays}
          onChange={(event) =>
            updatePrivacyDiagnosticsSettings({ logRetentionDays: Number(event.target.value) })
          }
        />
      </div>

      <div className="otx-settings-screen__button-row">
        <button type="button" className="otx-button otx-button--secondary">
          {t('settings.privacy.exportSupportBundle')}
        </button>
        <button type="button" className="otx-button otx-button--secondary">
          {t('settings.privacy.clearPartialTransfers')}
        </button>
      </div>

      <p className="otx-settings-notice">{t(privacy.networkUpdatePolicySummaryKey)}</p>
    </section>
  );
}
