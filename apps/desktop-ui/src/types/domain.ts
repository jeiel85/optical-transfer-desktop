import type { MessageKey } from '../i18n/messages';

/**
 * Domain types for the desktop UI scaffold.
 *
 * There is no live Tauri IPC bridge yet (see apps/desktop/src-tauri, which is an
 * out-of-scope placeholder for this goal). These types describe the shape the UI
 * expects backend snapshots to arrive in, informed by docs/07_UI_UX_SPECIFICATION.md.
 * They intentionally do not need to mirror any Rust crate's exact field names —
 * once a real IPC layer exists, a validated mapping/adapter layer should sit
 * between the wire payload and these types (see docs/14_CODING_STANDARDS.md #3:
 * "Runtime IPC payloads are parsed with generated or handwritten schema validators").
 */

/** Qualitative optical link quality, shown as text (never color alone). */
export type LinkQuality = 'good' | 'fair' | 'poor';

/** A camera the user can select as the capture device. */
export interface CameraDevice {
  readonly id: string;
  readonly label: string;
}

export type ThemePreference = 'system' | 'light' | 'dark';

export type CollisionPolicy = 'ask' | 'rename' | 'overwrite' | 'skip';

export type ReceivePolicyMode = 'always_ask' | 'reject_all';

/** Pairing/verification progress, per docs/07 §3.3. */
export type VerificationState =
  | 'awaiting_local_confirmation'
  | 'awaiting_peer_confirmation'
  | 'verified';

/** Coarse workflow position, used to pick which screen renders. */
export type SessionPhase =
  | 'welcome'
  | 'alignment'
  | 'verification'
  | 'session_home'
  | 'incoming_batch_review'
  | 'transfer'
  | 'link_interrupted'
  | 'completion'
  | 'error';

export interface SessionSnapshot {
  readonly sessionId: string;
  readonly phase: SessionPhase;
  /** Generic by default (docs/07 §3.4); the peer has not chosen a nickname. */
  readonly peerLabel: string;
  readonly verificationState: VerificationState;
  /** Six digits, no separators; the UI is responsible for grouping/display. */
  readonly verificationCode: string;
  readonly linkQuality: LinkQuality;
  readonly sessionElapsedSeconds: number;
  /** Seconds since the last valid authenticated optical frame, if link-interrupted. */
  readonly secondsSinceLastValidFrame: number;
  /** Seconds remaining before the interrupted session is torn down. */
  readonly interruptionGraceSecondsRemaining: number;
}

export type StreamDirection = 'sending' | 'receiving';

export type TransferState =
  | 'active'
  | 'paused'
  | 'finalizing'
  | 'completed'
  | 'failed';

export interface TransferSnapshot {
  readonly transferId: string;
  readonly fileName: string;
  readonly direction: StreamDirection;
  readonly state: TransferState;
  readonly totalBytes: number;
  /** Optically received but not yet authenticated/verified. */
  readonly receivedUnverifiedBytes: number;
  /** The figure the main percentage/progress must be based on (docs/07 §3.6). */
  readonly verifiedBytes: number;
  readonly verifiedBytesPerSecond: number;
  readonly etaSeconds: number | null;
}

export interface IncomingFileOffer {
  readonly sanitizedFileName: string;
  readonly sizeBytes: number;
}

export interface IncomingBatchSnapshot {
  readonly senderLabel: string;
  readonly files: readonly IncomingFileOffer[];
  readonly destinationDirectory: string;
  readonly collisionPolicy: CollisionPolicy;
  readonly availableFreeBytes: number;
}

/** Stable, user-facing error shape (docs/07 §3.9, docs/14 "stable ErrorCode catalog"). */
export interface PublicError {
  /** Stable machine-readable code, e.g. "OTX-STORAGE-FULL". Language-independent. */
  readonly code: string;
  /** Localization keys, not raw text (docs/14 #3: "All user-visible text comes
   * from localization resources, including errors"). */
  readonly titleKey: MessageKey;
  readonly explanationKey: MessageKey;
  readonly correctiveActionKey: MessageKey;
  readonly correlationId: string;
  readonly diagnosticsAvailable: boolean;
}

export interface CompletionSnapshot {
  readonly direction: StreamDirection;
  readonly fileName: string;
  readonly destinationDirectory?: string;
  readonly sha256Hex?: string;
}

export interface CameraSettings {
  readonly deviceId: string | null;
  readonly preferredResolution: string;
  readonly preferredFrameRate: number;
  readonly mirrorPreviewOnly: boolean;
  readonly autofocusEnabled: boolean;
  readonly autoExposureEnabled: boolean;
}

export interface GeneralSettings {
  readonly destinationDirectory: string;
  readonly collisionPolicy: CollisionPolicy;
  readonly closeBehavior: 'ask' | 'minimize_to_tray' | 'exit';
  readonly startMinimized: boolean;
  readonly rememberLastCamera: boolean;
  readonly theme: ThemePreference;
}

export interface ReceivePolicySettings {
  readonly mode: ReceivePolicyMode;
}

export type LogLevel = 'error' | 'warn' | 'info' | 'debug' | 'trace';

export interface PrivacyDiagnosticsSettings {
  readonly logLevel: LogLevel;
  readonly logRetentionDays: number;
  readonly networkUpdatePolicySummaryKey: MessageKey;
}

export type CompatibilityProfile = 'compatibility_mode' | 'performance_mode';

export interface AdvancedSettings {
  readonly maxIncomingFileSizeBytes: number;
  readonly maxSessionIdleSeconds: number;
  readonly compatibilityProfileLock: CompatibilityProfile | 'auto';
  readonly disableCompression: boolean;
  readonly disableRaptorQ: boolean;
  /** Only ever available/rendered in development builds. */
  readonly developerProtocolTraceAvailable: boolean;
  readonly developerProtocolTraceEnabled: boolean;
}

export interface SettingsSnapshot {
  readonly general: GeneralSettings;
  readonly camera: CameraSettings;
  readonly receivePolicy: ReceivePolicySettings;
  readonly privacyDiagnostics: PrivacyDiagnosticsSettings;
  readonly advanced: AdvancedSettings;
}
