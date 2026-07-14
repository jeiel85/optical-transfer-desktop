import { useI18n } from '../../i18n/useI18n';
import type { MessageKey } from '../../i18n/messages';

export interface AppHeaderProps {
  /** One of the securityState.* keys — security state must always be explicit (docs/07 §1). */
  readonly securityStateKey: MessageKey;
  readonly onOpenSettings: () => void;
}

export function AppHeader({ securityStateKey, onOpenSettings }: AppHeaderProps) {
  const { t } = useI18n();
  const statusText = t(securityStateKey);
  return (
    <header className="otx-app-header">
      <span className="otx-app-header__title">{t('common.appName')}</span>
      <span
        className="otx-app-header__status"
        aria-label={`${t('app.header.statusLabel')}: ${statusText}`}
      >
        {statusText}
      </span>
      <button type="button" className="otx-button otx-button--ghost" onClick={onOpenSettings}>
        {t('app.header.settingsButton')}
      </button>
    </header>
  );
}
