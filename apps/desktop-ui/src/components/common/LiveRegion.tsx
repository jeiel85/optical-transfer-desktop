import { useAnnouncedMessage } from '../../hooks/useLiveAnnouncer';

/** Single shared ARIA live region for status-change announcements (docs/07 §5). */
export function LiveRegion() {
  const message = useAnnouncedMessage();
  return (
    <div className="visually-hidden" role="status" aria-live="polite" aria-atomic="true">
      {message}
    </div>
  );
}
