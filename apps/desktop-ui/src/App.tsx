import { useEffect } from 'react';
import './App.css';
import { LiveRegion } from './components/common/LiveRegion';
import { AppHeader } from './components/layout/AppHeader';
import { ScaffoldPreviewNav } from './components/layout/ScaffoldPreviewNav';
import { I18nProvider } from './i18n/I18nProvider';
import type { MessageKey } from './i18n/messages';
import { useI18n } from './i18n/useI18n';
import {
  mockCompletionReceived,
  mockCompletionSent,
  mockSessionSnapshotAwaitingLocal,
  mockSessionSnapshotInterrupted,
  mockSessionSnapshotVerified,
} from './mock/mockData';
import { AlignmentScreen } from './screens/AlignmentScreen';
import { CompletionScreen } from './screens/CompletionScreen';
import { ErrorViewScreen } from './screens/ErrorViewScreen';
import { IncomingBatchReviewScreen } from './screens/IncomingBatchReviewScreen';
import { LinkInterruptionScreen } from './screens/LinkInterruptionScreen';
import { SessionHomeScreen } from './screens/SessionHomeScreen';
import { SettingsScreen } from './screens/settings/SettingsScreen';
import { TransferViewScreen } from './screens/TransferViewScreen';
import { VerificationScreen } from './screens/VerificationScreen';
import { WelcomeScreen } from './screens/WelcomeScreen';
import {
  applyCompletionSnapshot,
  applySessionSnapshot,
  setScaffoldScreen,
  useAppState,
  type ScaffoldScreen,
} from './store/appStore';
import type { SessionSnapshot } from './types/domain';

/** Canonical session snapshot to load when the scaffold's preview nav jumps
 * straight to a screen, so it always shows representative sample content
 * instead of whatever state an earlier interactive flow left behind. Screens
 * not listed here don't depend on session verification/link state. */
const SESSION_SNAPSHOT_BY_SCREEN: Partial<Record<ScaffoldScreen, SessionSnapshot>> = {
  verification: mockSessionSnapshotAwaitingLocal,
  session_home: mockSessionSnapshotVerified,
  incoming_batch_review: mockSessionSnapshotVerified,
  transfer: mockSessionSnapshotVerified,
  link_interrupted: mockSessionSnapshotInterrupted,
};

const SECURITY_STATE_KEY_BY_SCREEN: Record<ScaffoldScreen, MessageKey> = {
  welcome: 'securityState.unpaired',
  alignment: 'securityState.unpaired',
  verification: 'securityState.encryptedUnverified',
  session_home: 'securityState.verified',
  incoming_batch_review: 'securityState.verified',
  transfer: 'securityState.verified',
  link_interrupted: 'securityState.interrupted',
  completion_received: 'securityState.completed',
  completion_sent: 'securityState.completed',
  error: 'securityState.unpaired',
  settings: 'securityState.unpaired',
};

function renderScreen(screen: ScaffoldScreen) {
  switch (screen) {
    case 'welcome':
      return <WelcomeScreen />;
    case 'alignment':
      return <AlignmentScreen />;
    case 'verification':
      return <VerificationScreen />;
    case 'session_home':
      return <SessionHomeScreen />;
    case 'incoming_batch_review':
      return <IncomingBatchReviewScreen />;
    case 'transfer':
      return <TransferViewScreen />;
    case 'link_interrupted':
      return <LinkInterruptionScreen />;
    case 'completion_received':
    case 'completion_sent':
      return <CompletionScreen />;
    case 'error':
      return <ErrorViewScreen />;
    case 'settings':
      return <SettingsScreen />;
    default:
      return null;
  }
}

function AppShell() {
  const { scaffoldScreen, settings } = useAppState();
  const { t } = useI18n();

  useEffect(() => {
    document.title = t('common.appName');
  }, [t]);

  useEffect(() => {
    const root = document.documentElement;
    if (settings.general.theme === 'system') {
      delete root.dataset.otxTheme;
    } else {
      root.dataset.otxTheme = settings.general.theme;
    }
  }, [settings.general.theme]);

  function handleSelectScreen(screen: ScaffoldScreen): void {
    if (screen === 'completion_received') {
      applyCompletionSnapshot(mockCompletionReceived);
    } else if (screen === 'completion_sent') {
      applyCompletionSnapshot(mockCompletionSent);
    }
    const sessionSnapshot = SESSION_SNAPSHOT_BY_SCREEN[screen];
    if (sessionSnapshot) {
      applySessionSnapshot(sessionSnapshot);
    }
    setScaffoldScreen(screen);
  }

  return (
    <div className="otx-app">
      <LiveRegion />
      <AppHeader
        securityStateKey={SECURITY_STATE_KEY_BY_SCREEN[scaffoldScreen]}
        onOpenSettings={() => setScaffoldScreen('settings')}
      />
      <ScaffoldPreviewNav currentScreen={scaffoldScreen} onSelectScreen={handleSelectScreen} />
      <main className="otx-app__main">{renderScreen(scaffoldScreen)}</main>
    </div>
  );
}

export function App() {
  return (
    <I18nProvider>
      <AppShell />
    </I18nProvider>
  );
}
