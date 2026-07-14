export interface CameraPreviewPaneProps {
  /** Accessible name for the preview region. */
  readonly label: string;
  readonly guideLabel?: string;
  readonly showTargetGuide?: boolean;
}

/**
 * Stand-in for the live camera preview (docs/07 §3.2 "live preview with
 * target guide"). There is no real camera capture pipeline wired into this
 * frontend yet (that lives in otx-camera; out of scope here), so this
 * renders a labeled placeholder plus the alignment guide overlay described
 * in the spec.
 */
export function CameraPreviewPane({
  label,
  guideLabel,
  showTargetGuide = true,
}: CameraPreviewPaneProps) {
  return (
    <figure className="otx-camera-preview">
      <figcaption className="visually-hidden">{label}</figcaption>
      <div className="otx-camera-preview__placeholder" aria-hidden="true">
        <span className="otx-camera-preview__icon">🎥</span>
      </div>
      {showTargetGuide ? (
        <div className="otx-camera-preview__guide">
          {guideLabel ? (
            <span className="otx-camera-preview__guide-label">{guideLabel}</span>
          ) : null}
        </div>
      ) : null}
    </figure>
  );
}
