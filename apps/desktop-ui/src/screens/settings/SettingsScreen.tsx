import { useState } from 'react';
import { ActionBar } from '../../components/layout/ActionBar';
import { useI18n } from '../../i18n/useI18n';
import type { MessageKey } from '../../i18n/messages';
import { setScaffoldScreen } from '../../store/appStore';
import { AdvancedSettingsPanel } from './AdvancedSettingsPanel';
import { CameraSettingsPanel } from './CameraSettingsPanel';
import { GeneralSettingsPanel } from './GeneralSettingsPanel';
import { PrivacyDiagnosticsSettingsPanel } from './PrivacyDiagnosticsSettingsPanel';
import { ReceivePolicySettingsPanel } from './ReceivePolicySettingsPanel';

interface SettingsTab {
  readonly id: 'general' | 'camera' | 'receivePolicy' | 'privacyDiagnostics' | 'advanced';
  readonly labelKey: MessageKey;
}

const TABS: readonly SettingsTab[] = [
  { id: 'general', labelKey: 'settings.tabs.general' },
  { id: 'camera', labelKey: 'settings.tabs.camera' },
  { id: 'receivePolicy', labelKey: 'settings.tabs.receivePolicy' },
  { id: 'privacyDiagnostics', labelKey: 'settings.tabs.privacyDiagnostics' },
  { id: 'advanced', labelKey: 'settings.tabs.advanced' },
];

/** docs/07 §4 Settings: General / Camera / Receive policy / Privacy and
 * diagnostics / Advanced, as a standard keyboard-accessible tab panel. */
export function SettingsScreen() {
  const { t } = useI18n();
  const [activeTabId, setActiveTabId] = useState<SettingsTab['id']>('general');

  return (
    <section className="otx-screen otx-settings-screen" aria-labelledby="settings-heading">
      <h1 id="settings-heading">{t('common.settings')}</h1>

      <div role="tablist" aria-label={t('common.settings')} className="otx-settings-screen__tablist">
        {TABS.map((tab) => (
          <button
            key={tab.id}
            type="button"
            role="tab"
            id={`settings-tab-${tab.id}`}
            aria-selected={activeTabId === tab.id}
            aria-controls={`settings-panel-${tab.id}`}
            className={
              activeTabId === tab.id ? 'otx-tab otx-tab--active' : 'otx-tab'
            }
            onClick={() => setActiveTabId(tab.id)}
          >
            {t(tab.labelKey)}
          </button>
        ))}
      </div>

      <div
        role="tabpanel"
        id={`settings-panel-${activeTabId}`}
        aria-labelledby={`settings-tab-${activeTabId}`}
        className="otx-settings-screen__panel"
      >
        {activeTabId === 'general' ? <GeneralSettingsPanel /> : null}
        {activeTabId === 'camera' ? <CameraSettingsPanel /> : null}
        {activeTabId === 'receivePolicy' ? <ReceivePolicySettingsPanel /> : null}
        {activeTabId === 'privacyDiagnostics' ? <PrivacyDiagnosticsSettingsPanel /> : null}
        {activeTabId === 'advanced' ? <AdvancedSettingsPanel /> : null}
      </div>

      <ActionBar
        secondary={
          <button
            type="button"
            className="otx-button otx-button--secondary"
            onClick={() => setScaffoldScreen('welcome')}
          >
            {t('common.back')}
          </button>
        }
      />
    </section>
  );
}
