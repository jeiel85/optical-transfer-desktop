// Camera Preview component — consumes binary JPEG frames from Tauri event channel
import React, { useRef, useEffect } from 'react';
import { useTranslation } from 'react-i18next';
import { useAppStore } from '../store/appStore';

interface CameraPreviewProps {
  className?: string;
  showGuideOverlay?: boolean;
}

export function CameraPreview({ className, showGuideOverlay = false }: CameraPreviewProps) {
  const { t } = useTranslation();
  const cameraPreviewUrl = useAppStore((s) => s.cameraPreviewUrl);
  const imgRef = useRef<HTMLImageElement>(null);

  return (
    <div
      className={className}
      style={{
        position: 'relative',
        background: '#000',
        borderRadius: 8,
        overflow: 'hidden',
        display: 'flex',
        alignItems: 'center',
        justifyContent: 'center',
      }}
      role="img"
      aria-label={t('alignment.cameraPreview')}
    >
      {cameraPreviewUrl ? (
        <img
          ref={imgRef}
          src={cameraPreviewUrl}
          alt=""
          style={{
            width: '100%',
            height: '100%',
            objectFit: 'cover',
            display: 'block',
          }}
        />
      ) : (
        <div style={{ color: 'rgba(255,255,255,0.3)', fontSize: 13, textAlign: 'center', padding: 16 }}>
          <CameraIcon />
          <p style={{ marginTop: 8 }}>{t('alignment.cameraPreview')}</p>
        </div>
      )}

      {/* Guide overlay — crosshair + alignment rectangle */}
      {showGuideOverlay && (
        <svg
          style={{
            position: 'absolute',
            inset: 0,
            width: '100%',
            height: '100%',
            pointerEvents: 'none',
          }}
          viewBox="0 0 100 100"
          preserveAspectRatio="none"
          aria-hidden="true"
        >
          {/* Corner guides */}
          <path d="M20,20 L20,30 M20,20 L30,20" stroke="rgba(61,142,240,0.7)" strokeWidth="1.5" fill="none"/>
          <path d="M80,20 L80,30 M80,20 L70,20" stroke="rgba(61,142,240,0.7)" strokeWidth="1.5" fill="none"/>
          <path d="M20,80 L20,70 M20,80 L30,80" stroke="rgba(61,142,240,0.7)" strokeWidth="1.5" fill="none"/>
          <path d="M80,80 L80,70 M80,80 L70,80" stroke="rgba(61,142,240,0.7)" strokeWidth="1.5" fill="none"/>
          {/* Center crosshair */}
          <line x1="47" y1="50" x2="53" y2="50" stroke="rgba(255,255,255,0.4)" strokeWidth="0.8"/>
          <line x1="50" y1="47" x2="50" y2="53" stroke="rgba(255,255,255,0.4)" strokeWidth="0.8"/>
        </svg>
      )}
    </div>
  );
}

function CameraIcon() {
  return (
    <svg width="32" height="32" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.5">
      <path d="M23 19a2 2 0 0 1-2 2H3a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h4l2-3h6l2 3h4a2 2 0 0 1 2 2z"/>
      <circle cx="12" cy="13" r="4"/>
    </svg>
  );
}
