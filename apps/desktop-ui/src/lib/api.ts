// Tauri IPC wrapper — typed invoke/event helpers
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import type {
  AppSnapshotDto,
  VersionDto,
  CameraDescriptorDto,
  SettingsDto,
  OperationResult,
  LinkMetricsDto,
  AppErrorDto,
} from '../types/ipc';

// ── Commands ─────────────────────────────────────────────────

export const api = {
  getVersion: (): Promise<VersionDto> =>
    invoke('app_get_version'),

  getSnapshot: (): Promise<AppSnapshotDto> =>
    invoke('app_get_snapshot'),

  listCameras: (): Promise<CameraDescriptorDto[]> =>
    invoke('camera_list'),

  selectCamera: (cameraId: string): Promise<OperationResult> =>
    invoke('camera_select', { cameraId }),

  displayPresented: (token: string, uiTimestampMs: number): Promise<OperationResult> =>
    invoke('display_presented', { token, uiTimestampMs }),

  startPairing: (): Promise<OperationResult<string>> =>
    invoke('session_start_pairing'),

  confirmSas: (pairingId: string, accepted: boolean): Promise<OperationResult> =>
    invoke('session_confirm_sas', { pairingId, accepted }),

  disconnect: (reason?: string): Promise<OperationResult> =>
    invoke('session_disconnect', { reason: reason ?? null }),

  offerFiles: (paths: string[]): Promise<OperationResult<string>> =>
    invoke('transfer_offer_files', { paths }),

  respondOffer: (batchId: string, accepted: boolean, destination: string): Promise<OperationResult> =>
    invoke('transfer_respond_offer', { batchId, accepted, destination }),

  pauseTransfer: (transferId: string): Promise<OperationResult> =>
    invoke('transfer_pause', { transferId }),

  resumeTransfer: (transferId: string): Promise<OperationResult> =>
    invoke('transfer_resume', { transferId }),

  cancelTransfer: (transferId: string): Promise<OperationResult> =>
    invoke('transfer_cancel', { transferId }),

  getSettings: (): Promise<SettingsDto> =>
    invoke('settings_get'),

  updateSettings: (patch: Partial<SettingsDto>): Promise<SettingsDto> =>
    invoke('settings_update', { patch }),

  exportDiagnostics: (): Promise<OperationResult<string>> =>
    invoke('diagnostics_export'),
};

// ── Event subscriptions ───────────────────────────────────────

type UnlistenFn = () => void;

export function subscribeSnapshot(cb: (snapshot: AppSnapshotDto) => void): Promise<UnlistenFn> {
  return listen<AppSnapshotDto>('otx.app.snapshot', (event) => cb(event.payload));
}

export function subscribeLinkMetrics(cb: (metrics: LinkMetricsDto) => void): Promise<UnlistenFn> {
  return listen<LinkMetricsDto>('otx.link.metrics', (event) => cb(event.payload));
}

export function subscribeDisplaySymbol(
  cb: (token: string, matrix: Uint8Array) => void
): Promise<UnlistenFn> {
  return listen<{ token: string; matrix: number[] }>('otx.display.symbol', (event) => {
    cb(event.payload.token, new Uint8Array(event.payload.matrix));
  });
}

export function subscribeCameraPreview(cb: (jpegBytes: Uint8Array) => void): Promise<UnlistenFn> {
  return listen<number[]>('otx.camera.preview', (event) => {
    cb(new Uint8Array(event.payload));
  });
}

export function subscribeUserAttention(cb: (payload: unknown) => void): Promise<UnlistenFn> {
  return listen('otx.user.attention', (event) => cb(event.payload));
}

export function subscribeOperationResult(
  cb: (result: OperationResult) => void
): Promise<UnlistenFn> {
  return listen<OperationResult>('otx.operation.result', (event) => cb(event.payload));
}

// ── Formatting utilities ─────────────────────────────────────

export function formatBytes(bytes: number, decimals = 1): string {
  if (bytes === 0) return '0 B';
  const k = 1024;
  const sizes = ['B', 'KB', 'MB', 'GB', 'TB'];
  const i = Math.floor(Math.log(bytes) / Math.log(k));
  return `${parseFloat((bytes / Math.pow(k, i)).toFixed(decimals))} ${sizes[i]}`;
}

export function formatDuration(secs: number): string {
  const h = Math.floor(secs / 3600);
  const m = Math.floor((secs % 3600) / 60);
  const s = Math.floor(secs % 60);
  if (h > 0) return `${h}:${String(m).padStart(2, '0')}:${String(s).padStart(2, '0')}`;
  return `${m}:${String(s).padStart(2, '0')}`;
}

export function formatEta(secs: number | null): string {
  if (secs === null) return '—';
  if (secs < 60) return `${Math.ceil(secs)}s`;
  return formatDuration(secs);
}
