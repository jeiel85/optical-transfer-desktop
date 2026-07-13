// Types for Tauri IPC — mirrors docs/15_API_CONTRACTS.md

export interface VersionDto {
  schemaVersion: 1;
  appVersion: string;
  protocolVersion: string;
  buildDate: string;
}

export interface CameraDescriptorDto {
  id: string;
  label: string;
  resolutions: Array<{ width: number; height: number; fps: number }>;
  busy: boolean;
}

export interface AppSnapshotDto {
  schemaVersion: 1;
  session: SessionSnapshotDto | null;
  pendingBatchOffer: BatchOfferDto | null;
  activeTransfers: TransferRowDto[];
  settings: SettingsDto;
  linkMetrics: LinkMetricsDto | null;
  error: AppErrorDto | null;
}

export interface SessionSnapshotDto {
  pairingId: string;
  state: SessionState;
  role: 'A' | 'B' | null;
  peerLabel: string | null;
  sasCode: string | null;   // 6-digit string e.g. "123456"
  sessionId: string | null;
  durationSecs: number;
}

export type SessionState =
  | 'Idle'
  | 'CameraReady'
  | 'Advertising'
  | 'Provisional'
  | 'AwaitingUserConfirm'
  | 'Confirming'
  | 'Established'
  | 'LinkDegraded'
  | 'Suspended'
  | 'Closing'
  | 'Closed';

export interface LinkMetricsDto {
  qualityScore: number;      // 0.0-1.0
  frameRateHz: number;
  symbolErrorRate: number;
  rttMs: number | null;
  profileName: string;
}

export interface BatchOfferDto {
  batchId: string;
  senderLabel: string;
  files: BatchFileEntryDto[];
  totalBytes: number;
}

export interface BatchFileEntryDto {
  fileId: string;
  name: string;
  sizeBytes: number;
  mimeType: string | null;
}

export interface TransferRowDto {
  transferId: string;
  batchId: string;
  fileName: string;
  fileSizeBytes: number;
  direction: 'outgoing' | 'incoming';
  state: TransferState;
  verifiedBytes: number;
  speedBytesPerSec: number;
  etaSecs: number | null;
}

export type TransferState =
  | 'Preparing'
  | 'Sending'
  | 'Receiving'
  | 'Paused'
  | 'Completing'
  | 'Completed'
  | 'Cancelled'
  | 'Failed';

export interface SettingsDto {
  destinationDir: string;
  collisionPolicy: 'Ask' | 'Rename' | 'Reject';
  theme: 'dark' | 'light' | 'system';
  language: 'en' | 'ko';
  selectedCameraId: string | null;
  maxFileSizeMb: number;
  enableCompression: boolean;
  enableFec: boolean;
  logLevel: 'error' | 'warn' | 'info' | 'debug';
  idleTimeoutSecs: number;
  notifyOnComplete: boolean;
  notifyOnOffer: boolean;
}

export interface AppErrorDto {
  schemaVersion: 1;
  code: string;
  severity: 'info' | 'warning' | 'error' | 'fatal';
  messageKey: string;
  retryable: boolean;
  details?: Record<string, string | number | boolean>;
  operationId?: string;
}

// Operation result wrapper
export interface OperationResult<T = null> {
  ok: boolean;
  data: T | null;
  error: AppErrorDto | null;
}
