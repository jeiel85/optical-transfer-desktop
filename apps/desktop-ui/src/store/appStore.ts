/**
 * Minimal external store holding UI state "fed by backend snapshots"
 * (docs/14_CODING_STANDARDS.md #3). There is no live Tauri IPC bridge yet, so
 * this module also plays the role of the backend: actions mutate the store
 * directly instead of sending a Tauri command and waiting for an
 * `otx.*` event/channel to push a new snapshot back. When the real bridge
 * exists, only the bodies of the exported action functions change (issue a
 * command, await/subscribe for the resulting snapshot) — component code that
 * reads `useAppState()` and calls these actions should not need to change.
 *
 * Deliberately hand-rolled (no Redux/Zustand): the state shape is a handful
 * of flat snapshot objects with no derived/computed slices, so
 * `useSyncExternalStore` plus a plain module-level object covers it exactly,
 * and every action models an async round trip (setTimeout stand-in for an
 * awaited Tauri command) so the pending-state UI pattern below is real,
 * not simulated away by synchronous batching.
 */
import { useSyncExternalStore } from 'react';
import type {
  AdvancedSettings,
  CameraSettings,
  CompletionSnapshot,
  GeneralSettings,
  IncomingBatchSnapshot,
  PrivacyDiagnosticsSettings,
  PublicError,
  ReceivePolicySettings,
  SessionSnapshot,
  SettingsSnapshot,
  TransferSnapshot,
} from '../types/domain';
import {
  mockCompletionReceived,
  mockIncomingBatch,
  mockPublicErrorStorageFull,
  mockSessionSnapshotAwaitingLocal,
  mockSettingsSnapshot,
  mockTransferSnapshots,
} from '../mock/mockData';

/** Which screen the scaffold's dev-only preview navigation is showing.
 * This is separate from `SessionSnapshot.phase`: a real build derives the
 * visible screen from backend phase transitions, but this scaffold has no
 * backend to drive them, so a small nav lets every docs/07 §3.1-3.9 screen
 * be reached for review. */
export type ScaffoldScreen =
  | 'welcome'
  | 'alignment'
  | 'verification'
  | 'session_home'
  | 'incoming_batch_review'
  | 'transfer'
  | 'link_interrupted'
  | 'completion_received'
  | 'completion_sent'
  | 'error'
  | 'settings';

interface AppState {
  readonly scaffoldScreen: ScaffoldScreen;
  readonly session: SessionSnapshot;
  readonly transfers: readonly TransferSnapshot[];
  readonly incomingBatch: IncomingBatchSnapshot;
  readonly error: PublicError;
  readonly completion: CompletionSnapshot;
  readonly settings: SettingsSnapshot;
  /** Action ids with an in-flight simulated command; controls (Pause/Cancel/…)
   * consult this so repeated clicks while pending are no-ops (idempotent). */
  readonly pendingActionIds: ReadonlySet<string>;
}

const PENDING_ACTION_DELAY_MS = 350;

let state: AppState = {
  scaffoldScreen: 'welcome',
  session: mockSessionSnapshotAwaitingLocal,
  transfers: mockTransferSnapshots,
  incomingBatch: mockIncomingBatch,
  error: mockPublicErrorStorageFull,
  completion: mockCompletionReceived,
  settings: mockSettingsSnapshot,
  pendingActionIds: new Set(),
};

const listeners = new Set<() => void>();

function emit(): void {
  for (const listener of listeners) {
    listener();
  }
}

function setState(patch: Partial<AppState>): void {
  state = { ...state, ...patch };
  emit();
}

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

function getState(): AppState {
  return state;
}

export function useAppState(): AppState {
  return useSyncExternalStore(subscribe, getState);
}

export function isActionPending(actionId: string): boolean {
  return state.pendingActionIds.has(actionId);
}

/** Runs `apply` after a simulated command round trip, guarding against
 * duplicate submissions while one is already in flight for `actionId`. */
function runIdempotentAction(actionId: string, apply: () => void): void {
  if (state.pendingActionIds.has(actionId)) {
    return;
  }
  const nextPending = new Set(state.pendingActionIds);
  nextPending.add(actionId);
  setState({ pendingActionIds: nextPending });

  globalThis.setTimeout(() => {
    apply();
    const clearedPending = new Set(state.pendingActionIds);
    clearedPending.delete(actionId);
    setState({ pendingActionIds: clearedPending });
  }, PENDING_ACTION_DELAY_MS);
}

// ---- scaffold-only navigation ----

export function setScaffoldScreen(screen: ScaffoldScreen): void {
  setState({ scaffoldScreen: screen });
}

// ---- domain actions (each stands in for a future Tauri command) ----

export function confirmVerification(): void {
  runIdempotentAction('confirm-verification', () => {
    setState({
      session: { ...state.session, verificationState: 'awaiting_peer_confirmation' },
    });
  });
}

/** Models an unsolicited backend snapshot (the peer's own confirmation
 * arriving), as opposed to a user-invoked command — not idempotency-guarded. */
export function applyPeerVerificationConfirmed(): void {
  setState({
    session: { ...state.session, verificationState: 'verified', phase: 'session_home' },
    scaffoldScreen: 'session_home',
  });
}

export function pauseTransfer(transferId: string): void {
  runIdempotentAction(`pause-${transferId}`, () => {
    setState({
      transfers: state.transfers.map((transfer) =>
        transfer.transferId === transferId ? { ...transfer, state: 'paused' } : transfer,
      ),
    });
  });
}

export function resumeTransfer(transferId: string): void {
  runIdempotentAction(`resume-${transferId}`, () => {
    setState({
      transfers: state.transfers.map((transfer) =>
        transfer.transferId === transferId ? { ...transfer, state: 'active' } : transfer,
      ),
    });
  });
}

export function cancelTransfer(transferId: string): void {
  runIdempotentAction(`cancel-${transferId}`, () => {
    setState({
      transfers: state.transfers.filter((transfer) => transfer.transferId !== transferId),
    });
  });
}

export function acceptIncomingBatch(mode: 'selected' | 'all'): void {
  runIdempotentAction(`accept-batch-${mode}`, () => {
    setState({ scaffoldScreen: 'session_home' });
  });
}

export function rejectIncomingBatch(): void {
  runIdempotentAction('reject-batch', () => {
    setState({ scaffoldScreen: 'session_home' });
  });
}

export function endSession(): void {
  runIdempotentAction('end-session', () => {
    setState({ scaffoldScreen: 'welcome' });
  });
}

/** Pushes a new session snapshot, as a real backend session-state event
 * would. Used by the scaffold's preview navigation so, e.g., selecting
 * "Link interruption" actually shows a degraded/interrupted sample instead
 * of whatever the session happened to look like already. */
export function applySessionSnapshot(snapshot: SessionSnapshot): void {
  setState({ session: snapshot });
}

/** Pushes a new completion snapshot, as a real backend "otx.transfer.completed"
 * event would. Used by the scaffold's preview navigation to switch between
 * the received/sent completion examples. */
export function applyCompletionSnapshot(snapshot: CompletionSnapshot): void {
  setState({ completion: snapshot });
}

/** Pushes a new public error, as a real backend error event would. Used by
 * the scaffold's preview navigation and by the error screen's own example
 * switcher. */
export function applyPublicError(error: PublicError): void {
  setState({ error });
}

// ---- settings (each setter stands in for a future settings_update command) ----

function updateSettingsSlice<K extends keyof SettingsSnapshot>(
  key: K,
  patch: Partial<SettingsSnapshot[K]>,
): void {
  setState({
    settings: { ...state.settings, [key]: { ...state.settings[key], ...patch } },
  });
}

export function updateGeneralSettings(patch: Partial<GeneralSettings>): void {
  updateSettingsSlice('general', patch);
}

export function updateCameraSettings(patch: Partial<CameraSettings>): void {
  updateSettingsSlice('camera', patch);
}

export function updateReceivePolicySettings(patch: Partial<ReceivePolicySettings>): void {
  updateSettingsSlice('receivePolicy', patch);
}

export function updatePrivacyDiagnosticsSettings(
  patch: Partial<PrivacyDiagnosticsSettings>,
): void {
  updateSettingsSlice('privacyDiagnostics', patch);
}

export function updateAdvancedSettings(patch: Partial<AdvancedSettings>): void {
  updateSettingsSlice('advanced', patch);
}
