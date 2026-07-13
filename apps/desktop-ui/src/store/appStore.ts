// Zustand global store — driven by AppSnapshot events from Tauri
import { create } from 'zustand';
import type {
  AppSnapshotDto,
  SessionSnapshotDto,
  BatchOfferDto,
  TransferRowDto,
  SettingsDto,
  LinkMetricsDto,
  AppErrorDto,
  CameraDescriptorDto,
  SessionState,
} from '../types/ipc';

interface AppState {
  // Live state from snapshot
  snapshot: AppSnapshotDto | null;
  session: SessionSnapshotDto | null;
  pendingOffer: BatchOfferDto | null;
  transfers: TransferRowDto[];
  settings: SettingsDto | null;
  linkMetrics: LinkMetricsDto | null;
  error: AppErrorDto | null;

  // Camera list (fetched separately)
  cameras: CameraDescriptorDto[];

  // QR display token (from otx.display.symbol channel)
  displayToken: string | null;
  displayMatrix: Uint8Array | null;

  // Camera preview (from otx.camera.preview channel)
  cameraPreviewUrl: string | null;

  // Derived UI state
  sessionState: SessionState;
  isConnected: boolean;
  isTransferring: boolean;

  // Actions
  applySnapshot: (snapshot: AppSnapshotDto) => void;
  setLinkMetrics: (metrics: LinkMetricsDto) => void;
  setDisplaySymbol: (token: string, matrix: Uint8Array) => void;
  setCameraPreview: (url: string) => void;
  setCameras: (cameras: CameraDescriptorDto[]) => void;
  setSettings: (settings: SettingsDto) => void;
  clearError: () => void;
}

const defaultSettings: SettingsDto = {
  destinationDir: '',
  collisionPolicy: 'Ask',
  theme: 'dark',
  language: 'ko',
  selectedCameraId: null,
  maxFileSizeMb: 2048,
  enableCompression: true,
  enableFec: true,
  logLevel: 'info',
  idleTimeoutSecs: 300,
  notifyOnComplete: true,
  notifyOnOffer: true,
};

export const useAppStore = create<AppState>((set) => ({
  snapshot: null,
  session: null,
  pendingOffer: null,
  transfers: [],
  settings: defaultSettings,
  linkMetrics: null,
  error: null,
  cameras: [],
  displayToken: null,
  displayMatrix: null,
  cameraPreviewUrl: null,
  sessionState: 'Idle',
  isConnected: false,
  isTransferring: false,

  applySnapshot: (snapshot) =>
    set({
      snapshot,
      session: snapshot.session,
      pendingOffer: snapshot.pendingBatchOffer,
      transfers: snapshot.activeTransfers,
      settings: snapshot.settings,
      error: snapshot.error,
      linkMetrics: snapshot.linkMetrics,
      sessionState: snapshot.session?.state ?? 'Idle',
      isConnected: snapshot.session?.state === 'Established' ||
                   snapshot.session?.state === 'LinkDegraded',
      isTransferring: snapshot.activeTransfers.some(
        (t) => t.state === 'Sending' || t.state === 'Receiving'
      ),
    }),

  setLinkMetrics: (metrics) => set({ linkMetrics: metrics }),

  setDisplaySymbol: (token, matrix) =>
    set({ displayToken: token, displayMatrix: matrix }),

  setCameraPreview: (url) => set({ cameraPreviewUrl: url }),

  setCameras: (cameras) => set({ cameras }),

  setSettings: (settings) => set({ settings }),

  clearError: () => set({ error: null }),
}));
