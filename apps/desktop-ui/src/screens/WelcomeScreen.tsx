// Screen 1 — Welcome / Setup
import React, { useState, useEffect } from 'react';
import { useNavigate } from 'react-router-dom';
import { useTranslation } from 'react-i18next';
import { useAppStore } from '../store/appStore';
import { api } from '../lib/api';

export function WelcomeScreen() {
  const { t } = useTranslation();
  const navigate = useNavigate();
  const { cameras, setCameras, settings } = useAppStore();
  const [selectedCamera, setSelectedCamera] = useState<string>(settings?.selectedCameraId ?? '');
  const [destination, setDestination] = useState<string>(settings?.destinationDir ?? '');
  const [starting, setStarting] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    api.listCameras().then(setCameras).catch(() => setCameras([]));
  }, [setCameras]);

  async function handleStart() {
    setStarting(true);
    setError(null);
    try {
      if (selectedCamera) await api.selectCamera(selectedCamera);
      const result = await api.startPairing();
      if (result.ok) {
        navigate('/alignment');
      } else {
        setError(result.error?.code ?? 'Unknown error');
      }
    } catch (e) {
      setError(String(e));
    } finally {
      setStarting(false);
    }
  }

  return (
    <div className="animate-fade-in" style={{
      display: 'flex',
      flexDirection: 'column',
      alignItems: 'center',
      justifyContent: 'center',
      height: '100%',
      padding: 48,
      gap: 32,
    }}>
      {/* Logo + Title */}
      <div style={{ textAlign: 'center' }}>
        <div style={{
          width: 72, height: 72, borderRadius: 20,
          background: 'linear-gradient(135deg, #3d8ef0, #8b5cf6)',
          display: 'flex', alignItems: 'center', justifyContent: 'center',
          margin: '0 auto 16px', boxShadow: '0 8px 32px rgba(61,142,240,0.35)',
        }}>
          <svg width="40" height="40" viewBox="0 0 24 24" fill="none" stroke="white" strokeWidth="1.8">
            <circle cx="12" cy="12" r="10"/>
            <path d="M2 12 Q7 6 12 12 Q17 18 22 12"/>
            <path d="M12 2 Q6 7 12 12 Q18 7 12 2"/>
          </svg>
        </div>
        <h1 style={{ fontSize: 28, fontWeight: 700, color: '#e8eaf0', letterSpacing: -0.5 }}>
          {t('welcome.title')}
        </h1>
        <p className="text-secondary" style={{ marginTop: 8, maxWidth: 420 }}>
          {t('welcome.subtitle')}
        </p>
      </div>

      {/* Setup card */}
      <div className="card" style={{ width: '100%', maxWidth: 480, display: 'flex', flexDirection: 'column', gap: 20 }}>
        {/* Camera selector */}
        <div>
          <label className="font-medium text-sm" style={{ display: 'block', marginBottom: 6 }}>
            {t('welcome.cameraLabel')}
          </label>
          {cameras.length === 0 ? (
            <p className="text-warning text-sm">{t('welcome.noCameras')}</p>
          ) : (
            <select
              id="camera-select"
              className="input select"
              value={selectedCamera}
              onChange={(e) => setSelectedCamera(e.target.value)}
            >
              <option value="">{t('welcome.cameraPlaceholder')}</option>
              {cameras.map((c) => (
                <option key={c.id} value={c.id} disabled={c.busy}>
                  {c.label}{c.busy ? ' (사용 중)' : ''}
                </option>
              ))}
            </select>
          )}
        </div>

        {/* Destination folder */}
        <div>
          <label className="font-medium text-sm" style={{ display: 'block', marginBottom: 6 }}>
            {t('welcome.destinationLabel')}
          </label>
          <div style={{ display: 'flex', gap: 8 }}>
            <input
              id="destination-input"
              type="text"
              className="input"
              value={destination}
              onChange={(e) => setDestination(e.target.value)}
              placeholder="/Users/…"
              readOnly
            />
            <button
              id="browse-btn"
              className="btn btn-secondary"
              onClick={() => {/* dialog handled via Tauri */}}
              style={{ flexShrink: 0 }}
            >
              {t('welcome.destinationBrowse')}
            </button>
          </div>
        </div>

        {error && (
          <div className="badge badge-error" style={{ alignSelf: 'flex-start', fontSize: 12, padding: '4px 10px' }}>
            {error}
          </div>
        )}

        <button
          id="start-pairing-btn"
          className="btn btn-primary btn-lg"
          onClick={handleStart}
          disabled={starting || cameras.length === 0}
          style={{ width: '100%', marginTop: 4 }}
        >
          {starting ? (
            <span className="animate-spin" style={{ display: 'inline-block', width: 16, height: 16, border: '2px solid rgba(255,255,255,0.4)', borderTopColor: 'white', borderRadius: '50%' }}/>
          ) : null}
          {t('welcome.startPairing')}
        </button>
      </div>

      {/* Privacy notice */}
      <p className="text-tertiary text-xs" style={{ maxWidth: 420, textAlign: 'center', lineHeight: 1.6 }}>
        🔒 {t('welcome.privacy')}
      </p>
    </div>
  );
}
