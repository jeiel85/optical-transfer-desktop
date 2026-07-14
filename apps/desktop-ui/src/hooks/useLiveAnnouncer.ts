/**
 * Global "status changes announced through ARIA live regions without
 * excessive repetition" (docs/07_UI_UX_SPECIFICATION.md §5). A single
 * `<LiveRegion />` (see src/components/common/LiveRegion.tsx) is mounted once
 * near the app root; screens call `announce()` when their headline status
 * text changes. Re-announcing the same message is a no-op so assistive
 * technology is not spammed on every re-render.
 */
import { useSyncExternalStore } from 'react';

interface AnnouncementState {
  readonly message: string;
  readonly announcedAt: number;
}

let state: AnnouncementState = { message: '', announcedAt: 0 };
const listeners = new Set<() => void>();

function emit(): void {
  for (const listener of listeners) {
    listener();
  }
}

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

function getState(): AnnouncementState {
  return state;
}

export function announce(message: string): void {
  if (message.length === 0 || message === state.message) {
    return;
  }
  state = { message, announcedAt: Date.now() };
  emit();
}

export function useAnnouncedMessage(): string {
  return useSyncExternalStore(subscribe, getState).message;
}
