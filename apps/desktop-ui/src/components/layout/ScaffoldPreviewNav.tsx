import { useI18n } from '../../i18n/useI18n';
import { SUPPORTED_LOCALES, type Locale, type MessageKey } from '../../i18n/messages';
import type { ScaffoldScreen } from '../../store/appStore';

interface ScreenOption {
  readonly id: ScaffoldScreen;
  readonly labelKey: MessageKey;
}

const SCREEN_OPTIONS: readonly ScreenOption[] = [
  { id: 'welcome', labelKey: 'devNav.option.welcome' },
  { id: 'alignment', labelKey: 'devNav.option.alignment' },
  { id: 'verification', labelKey: 'devNav.option.verification' },
  { id: 'session_home', labelKey: 'devNav.option.sessionHome' },
  { id: 'incoming_batch_review', labelKey: 'devNav.option.incomingBatchReview' },
  { id: 'transfer', labelKey: 'devNav.option.transfer' },
  { id: 'link_interrupted', labelKey: 'devNav.option.linkInterrupted' },
  { id: 'completion_received', labelKey: 'devNav.option.completionReceived' },
  { id: 'completion_sent', labelKey: 'devNav.option.completionSent' },
  { id: 'error', labelKey: 'devNav.option.error' },
  { id: 'settings', labelKey: 'devNav.option.settings' },
];

export interface ScaffoldPreviewNavProps {
  readonly currentScreen: ScaffoldScreen;
  readonly onSelectScreen: (screen: ScaffoldScreen) => void;
}

/**
 * Scaffold-only navigation so every docs/07 §3.1-3.9 screen state and the
 * settings screen can be reached for review without a real backend driving
 * phase transitions. Not part of the product UI/chrome; kept visually
 * distinct (see index.css / App.css `.otx-scaffold-nav`).
 */
export function ScaffoldPreviewNav({ currentScreen, onSelectScreen }: ScaffoldPreviewNavProps) {
  const { t, locale, setLocale } = useI18n();

  return (
    <div className="otx-scaffold-nav">
      <p className="otx-scaffold-nav__heading">{t('devNav.heading')}</p>
      <div className="otx-scaffold-nav__controls">
        <label className="otx-scaffold-nav__field">
          {t('devNav.screenLabel')}
          <select
            value={currentScreen}
            onChange={(event) => onSelectScreen(event.target.value as ScaffoldScreen)}
          >
            {SCREEN_OPTIONS.map((option) => (
              <option key={option.id} value={option.id}>
                {t(option.labelKey)}
              </option>
            ))}
          </select>
        </label>
        <label className="otx-scaffold-nav__field">
          {t('devNav.localeLabel')}
          <select value={locale} onChange={(event) => setLocale(event.target.value as Locale)}>
            {SUPPORTED_LOCALES.map((supportedLocale) => (
              <option key={supportedLocale} value={supportedLocale}>
                {supportedLocale.toUpperCase()}
              </option>
            ))}
          </select>
        </label>
      </div>
    </div>
  );
}
