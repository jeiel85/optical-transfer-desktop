import { useI18n } from '../../i18n/useI18n';
import { updateGeneralSettings, useAppState } from '../../store/appStore';
import type { CollisionPolicy, GeneralSettings, ThemePreference } from '../../types/domain';

const COLLISION_POLICIES: readonly CollisionPolicy[] = ['ask', 'rename', 'overwrite', 'skip'];
const CLOSE_BEHAVIORS: readonly GeneralSettings['closeBehavior'][] = [
  'ask',
  'minimize_to_tray',
  'exit',
];
const THEMES: readonly ThemePreference[] = ['system', 'light', 'dark'];

const CLOSE_BEHAVIOR_LABEL_KEY = {
  ask: 'settings.general.closeBehaviorOption.ask',
  minimize_to_tray: 'settings.general.closeBehaviorOption.minimizeToTray',
  exit: 'settings.general.closeBehaviorOption.exit',
} as const;

const THEME_LABEL_KEY = {
  system: 'settings.general.themeOption.system',
  light: 'settings.general.themeOption.light',
  dark: 'settings.general.themeOption.dark',
} as const;

/** docs/07 §4 General settings. */
export function GeneralSettingsPanel() {
  const { t } = useI18n();
  const { settings } = useAppState();
  const general = settings.general;

  return (
    <section aria-labelledby="settings-general-heading">
      <h2 id="settings-general-heading">{t('settings.general.title')}</h2>

      <div className="otx-form-field">
        <label htmlFor="general-destination">{t('settings.general.destinationDirectory')}</label>
        <input
          id="general-destination"
          type="text"
          value={general.destinationDirectory}
          onChange={(event) =>
            updateGeneralSettings({ destinationDirectory: event.target.value })
          }
        />
      </div>

      <div className="otx-form-field">
        <label htmlFor="general-collision-policy">{t('settings.general.collisionPolicy')}</label>
        <select
          id="general-collision-policy"
          value={general.collisionPolicy}
          onChange={(event) =>
            updateGeneralSettings({ collisionPolicy: event.target.value as CollisionPolicy })
          }
        >
          {COLLISION_POLICIES.map((policy) => (
            <option key={policy} value={policy}>
              {t(`collisionPolicy.${policy}`)}
            </option>
          ))}
        </select>
      </div>

      <div className="otx-form-field">
        <label htmlFor="general-close-behavior">{t('settings.general.closeBehavior')}</label>
        <select
          id="general-close-behavior"
          value={general.closeBehavior}
          onChange={(event) =>
            updateGeneralSettings({
              closeBehavior: event.target.value as GeneralSettings['closeBehavior'],
            })
          }
        >
          {CLOSE_BEHAVIORS.map((behavior) => (
            <option key={behavior} value={behavior}>
              {t(CLOSE_BEHAVIOR_LABEL_KEY[behavior])}
            </option>
          ))}
        </select>
      </div>

      <div className="otx-form-field otx-form-field--checkbox">
        <input
          id="general-start-minimized"
          type="checkbox"
          checked={general.startMinimized}
          onChange={(event) => updateGeneralSettings({ startMinimized: event.target.checked })}
        />
        <label htmlFor="general-start-minimized">{t('settings.general.startMinimized')}</label>
      </div>

      <div className="otx-form-field otx-form-field--checkbox">
        <input
          id="general-remember-camera"
          type="checkbox"
          checked={general.rememberLastCamera}
          onChange={(event) =>
            updateGeneralSettings({ rememberLastCamera: event.target.checked })
          }
        />
        <label htmlFor="general-remember-camera">{t('settings.general.rememberLastCamera')}</label>
      </div>

      <div className="otx-form-field">
        <label htmlFor="general-theme">{t('settings.general.theme')}</label>
        <select
          id="general-theme"
          value={general.theme}
          onChange={(event) =>
            updateGeneralSettings({ theme: event.target.value as ThemePreference })
          }
        >
          {THEMES.map((theme) => (
            <option key={theme} value={theme}>
              {t(THEME_LABEL_KEY[theme])}
            </option>
          ))}
        </select>
      </div>
    </section>
  );
}
