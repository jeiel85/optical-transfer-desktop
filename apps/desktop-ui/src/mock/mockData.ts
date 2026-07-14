/**
 * Representative sample data for every screen state, standing in for the
 * (not-yet-existing) Tauri IPC bridge. Internally consistent with the field
 * shapes in src/types/domain.ts and the example figures used throughout
 * docs/07_UI_UX_SPECIFICATION.md (e.g. the "34.2 MiB of 100 MiB", "18.7 KiB/s",
 * "1:53" countdown, and OTX-STORAGE-FULL examples).
 */
import type {
  AdvancedSettings,
  CameraDevice,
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

export const mockCameraDevices: readonly CameraDevice[] = [
  { id: 'cam-integrated-0', label: 'Integrated webcam' },
  { id: 'cam-usb-1', label: 'USB webcam (Logitech C920)' },
];

const MIB = 1024 * 1024;

export const mockSessionSnapshotAwaitingLocal: SessionSnapshot = {
  sessionId: 'sess-mock-0001',
  phase: 'verification',
  peerLabel: 'Unnamed device',
  verificationState: 'awaiting_local_confirmation',
  verificationCode: '042781',
  linkQuality: 'good',
  sessionElapsedSeconds: 14,
  secondsSinceLastValidFrame: 0,
  interruptionGraceSecondsRemaining: 60,
};

export const mockSessionSnapshotVerified: SessionSnapshot = {
  ...mockSessionSnapshotAwaitingLocal,
  phase: 'session_home',
  verificationState: 'verified',
  sessionElapsedSeconds: 245,
};

export const mockSessionSnapshotInterrupted: SessionSnapshot = {
  ...mockSessionSnapshotVerified,
  phase: 'link_interrupted',
  linkQuality: 'poor',
  secondsSinceLastValidFrame: 7,
  interruptionGraceSecondsRemaining: 113,
};

export const mockTransferSnapshots: readonly TransferSnapshot[] = [
  {
    transferId: 'xfer-0001',
    fileName: 'quarterly-report.pdf',
    direction: 'receiving',
    state: 'active',
    totalBytes: 100 * MIB,
    receivedUnverifiedBytes: 38 * MIB,
    verifiedBytes: 34.2 * MIB,
    verifiedBytesPerSecond: 18.7 * 1024,
    etaSeconds: 58 * 60,
  },
  {
    transferId: 'xfer-0002',
    fileName: 'site-photos.zip',
    direction: 'sending',
    state: 'finalizing',
    totalBytes: 512 * MIB,
    receivedUnverifiedBytes: 512 * MIB,
    verifiedBytes: 512 * MIB,
    verifiedBytesPerSecond: 0,
    etaSeconds: null,
  },
];

export const mockIncomingBatch: IncomingBatchSnapshot = {
  senderLabel: 'Unnamed device',
  files: [
    { sanitizedFileName: 'quarterly-report.pdf', sizeBytes: 100 * MIB },
    { sanitizedFileName: 'site-photos.zip', sizeBytes: 512 * MIB },
    { sanitizedFileName: 'notes.txt', sizeBytes: 4096 },
  ],
  destinationDirectory: 'D:\\Users\\me\\Documents\\OTX Received',
  collisionPolicy: 'ask',
  availableFreeBytes: 42 * 1024 * MIB,
};

export const mockPublicErrorStorageFull: PublicError = {
  code: 'OTX-STORAGE-FULL',
  titleKey: 'errors.storageFull.title',
  explanationKey: 'errors.storageFull.explanation',
  correctiveActionKey: 'errors.storageFull.correctiveAction',
  correlationId: '8D2A47F1',
  diagnosticsAvailable: true,
};

export const mockPublicErrorCameraPermission: PublicError = {
  code: 'OTX-CAMERA-002',
  titleKey: 'errors.cameraPermissionDenied.title',
  explanationKey: 'errors.cameraPermissionDenied.explanation',
  correctiveActionKey: 'errors.cameraPermissionDenied.correctiveAction',
  correlationId: '3B91E60C',
  diagnosticsAvailable: true,
};

export const mockCompletionReceived: CompletionSnapshot = {
  direction: 'receiving',
  fileName: 'quarterly-report.pdf',
  destinationDirectory: 'D:\\Users\\me\\Documents\\OTX Received',
  sha256Hex: 'e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b85',
};

export const mockCompletionSent: CompletionSnapshot = {
  direction: 'sending',
  fileName: 'site-photos.zip',
};

const mockGeneralSettings: GeneralSettings = {
  destinationDirectory: 'D:\\Users\\me\\Documents\\OTX Received',
  collisionPolicy: 'ask',
  closeBehavior: 'ask',
  startMinimized: false,
  rememberLastCamera: true,
  theme: 'system',
};

const mockCameraSettings: CameraSettings = {
  deviceId: 'cam-integrated-0',
  preferredResolution: '1280x720',
  preferredFrameRate: 30,
  mirrorPreviewOnly: true,
  autofocusEnabled: true,
  autoExposureEnabled: true,
};

const mockReceivePolicySettings: ReceivePolicySettings = {
  mode: 'always_ask',
};

const mockPrivacyDiagnosticsSettings: PrivacyDiagnosticsSettings = {
  logLevel: 'info',
  logRetentionDays: 14,
  networkUpdatePolicySummaryKey: 'settings.privacy.networkUpdatePolicySummary',
};

const mockAdvancedSettings: AdvancedSettings = {
  maxIncomingFileSizeBytes: 8 * 1024 * MIB,
  maxSessionIdleSeconds: 900,
  compatibilityProfileLock: 'auto',
  disableCompression: false,
  disableRaptorQ: false,
  developerProtocolTraceAvailable: false,
  developerProtocolTraceEnabled: false,
};

export const mockSettingsSnapshot: SettingsSnapshot = {
  general: mockGeneralSettings,
  camera: mockCameraSettings,
  receivePolicy: mockReceivePolicySettings,
  privacyDiagnostics: mockPrivacyDiagnosticsSettings,
  advanced: mockAdvancedSettings,
};
