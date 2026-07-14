import { useI18n } from '../../i18n/useI18n';
import { updateAdvancedSettings, useAppState } from '../../store/appStore';
import type { CompatibilityProfile } from '../../types/domain';

const MIB = 1024 * 1024;

const PROFILE_OPTIONS: readonly ('auto' | CompatibilityProfile)[] = [
  'auto',
  'compatibility_mode',
  'performance_mode',
];

/** docs/07 §4 Advanced settings. */
export function AdvancedSettingsPanel() {
  const { t } = useI18n();
  const { settings } = useAppState();
  const advanced = settings.advanced;

  return (
    <section aria-labelledby="settings-advanced-heading">
      <h2 id="settings-advanced-heading">{t('settings.advanced.title')}</h2>

      <div className="otx-form-field">
        <label htmlFor="advanced-max-file-size">
          {t('settings.advanced.maxIncomingFileSize')} (MiB)
        </label>
        <input
          id="advanced-max-file-size"
          type="number"
          min={1}
          value={Math.round(advanced.maxIncomingFileSizeBytes / MIB)}
          onChange={(event) =>
            updateAdvancedSettings({
              maxIncomingFileSizeBytes: Number(event.target.value) * MIB,
            })
          }
        />
      </div>

      <div className="otx-form-field">
        <label htmlFor="advanced-max-idle">
          {t('settings.advanced.maxSessionIdleTime')} ({t('sessionHome.sessionTimeLabel')} s)
        </label>
        <input
          id="advanced-max-idle"
          type="number"
          min={30}
          value={advanced.maxSessionIdleSeconds}
          onChange={(event) =>
            updateAdvancedSettings({ maxSessionIdleSeconds: Number(event.target.value) })
          }
        />
      </div>

      <div className="otx-form-field">
        <label htmlFor="advanced-profile-lock">
          {t('settings.advanced.compatibilityProfileLock')}
        </label>
        <select
          id="advanced-profile-lock"
          value={advanced.compatibilityProfileLock}
          onChange={(event) =>
            updateAdvancedSettings({
              compatibilityProfileLock: event.target.value as 'auto' | CompatibilityProfile,
            })
          }
        >
          {PROFILE_OPTIONS.map((option) => (
            <option key={option} value={option}>
              {t(`settings.advanced.compatibilityProfileOption.${option}`)}
            </option>
          ))}
        </select>
      </div>

      <div className="otx-form-field otx-form-field--checkbox">
        <input
          id="advanced-disable-compression"
          type="checkbox"
          checked={advanced.disableCompression}
          onChange={(event) =>
            updateAdvancedSettings({ disableCompression: event.target.checked })
          }
        />
        <label htmlFor="advanced-disable-compression">
          {t('settings.advanced.disableCompression')}
        </label>
      </div>

      <div className="otx-form-field otx-form-field--checkbox">
        <input
          id="advanced-disable-raptorq"
          type="checkbox"
          checked={advanced.disableRaptorQ}
          onChange={(event) => updateAdvancedSettings({ disableRaptorQ: event.target.checked })}
        />
        <label htmlFor="advanced-disable-raptorq">{t('settings.advanced.disableRaptorQ')}</label>
      </div>

      <div className="otx-form-field otx-form-field--checkbox">
        <input
          id="advanced-developer-trace"
          type="checkbox"
          disabled={!advanced.developerProtocolTraceAvailable}
          checked={advanced.developerProtocolTraceEnabled}
          onChange={(event) =>
            updateAdvancedSettings({ developerProtocolTraceEnabled: event.target.checked })
          }
        />
        <label htmlFor="advanced-developer-trace">
          {t('settings.advanced.developerProtocolTrace')}
        </label>
      </div>
      {!advanced.developerProtocolTraceAvailable ? (
        <p className="otx-settings-notice">
          {t('settings.advanced.developerProtocolTraceUnavailableNotice')}
        </p>
      ) : null}
    </section>
  );
}
