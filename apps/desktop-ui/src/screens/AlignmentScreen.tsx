// Screen 2 — Alignment (QR Display + Camera Preview + Step Progression)
import React, { useEffect } from 'react';
import { useNavigate } from 'react-router-dom';
import { useTranslation } from 'react-i18next';
import { useAppStore } from '../store/appStore';
import { api } from '../lib/api';
import { QrRenderer } from '../components/QrRenderer';
import { CameraPreview } from '../components/CameraPreview';
import { LinkQualityBars } from '../components/LinkQuality';

const SESSION_STEPS: Array<{ key: string; states: string[] }> = [
  { key: 'display',  states: ['Advertising'] },
  { key: 'detect',   states: ['Provisional'] },
  { key: 'negotiate',states: ['Provisional'] },
  { key: 'confirm',  states: ['AwaitingUserConfirm'] },
  { key: 'done',     states: ['Confirming', 'Established'] },
];

export function AlignmentScreen() {
  const { t } = useTranslation();
  const navigate = useNavigate();
  const { session, displayMatrix, displayToken, linkMetrics } = useAppStore();

  const sessionState = session?.state ?? 'Advertising';

  // Advance to verification when SAS ready
  useEffect(() => {
    if (sessionState === 'AwaitingUserConfirm') {
      navigate('/verification');
    }
  }, [sessionState, navigate]);

  // Already established (e.g. resume) → go home
  useEffect(() => {
    if (sessionState === 'Established') {
      navigate('/session');
    }
  }, [sessionState, navigate]);

  const currentStepIdx = SESSION_STEPS.findIndex((step) =>
    step.states.some((s) => s === sessionState)
  );

  async function handleCancel() {
    await api.disconnect('user_cancel');
    navigate('/');
  }

  async function handleDisplayPresented(token: string) {
    await api.displayPresented(token, Date.now()).catch(() => {});
  }

  // Demo matrix for when backend isn't running
  const DEMO_MODULES = 21;
  const demoMatrix = displayMatrix ?? new Uint8Array(DEMO_MODULES * DEMO_MODULES).fill(0).map((_, i) => {
    const r = Math.floor(i / DEMO_MODULES);
    const c = i % DEMO_MODULES;
    return ((r + c) % 3 === 0) ? 1 : 0;
  });

  return (
    <div className="animate-fade-in" style={{
      display: 'grid',
      gridTemplateColumns: '1fr 400px',
      gridTemplateRows: '1fr auto',
      height: '100%',
      gap: 16,
      padding: 20,
    }}>
      {/* Left — QR Display */}
      <div style={{ display: 'flex', flexDirection: 'column', gap: 12 }}>
        <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between' }}>
          <h2>{t('alignment.title')}</h2>
          <LinkQualityBars metrics={linkMetrics} />
        </div>
        <QrRenderer
          matrix={demoMatrix}
          modules={DEMO_MODULES}
          displayToken={displayToken}
          onPresented={handleDisplayPresented}
          style={{ flex: 1, minHeight: 0 }}
        />
      </div>

      {/* Right panel */}
      <div style={{ display: 'flex', flexDirection: 'column', gap: 12 }}>
        {/* Step progression */}
        <div className="card" style={{ padding: 16, display: 'flex', flexDirection: 'column', gap: 10 }}>
          {SESSION_STEPS.map((step, idx) => {
            const done = idx < currentStepIdx;
            const active = idx === currentStepIdx;
            return (
              <div key={step.key} style={{ display: 'flex', gap: 10, alignItems: 'flex-start' }}>
                {/* Step indicator */}
                <div style={{
                  width: 22, height: 22, borderRadius: '50%', flexShrink: 0,
                  display: 'flex', alignItems: 'center', justifyContent: 'center',
                  background: done ? 'var(--success)' : active ? 'var(--accent-primary)' : 'var(--bg-overlay)',
                  border: active ? '2px solid var(--accent-bright)' : '2px solid transparent',
                  fontSize: 11, fontWeight: 700, color: done || active ? 'white' : 'var(--text-tertiary)',
                  transition: 'all 0.3s ease',
                }}>
                  {done ? '✓' : idx + 1}
                </div>
                <div>
                  <p style={{
                    fontWeight: active ? 600 : 400,
                    color: active ? 'var(--text-primary)' : done ? 'var(--success)' : 'var(--text-tertiary)',
                    fontSize: 13,
                  }}>
                    {t(`alignment.steps.${step.key}`)}
                  </p>
                  {active && (
                    <p className="text-secondary" style={{ fontSize: 12, marginTop: 2 }}>
                      {t(`alignment.guidance.${step.key}`)}
                    </p>
                  )}
                </div>
              </div>
            );
          })}
        </div>

        {/* Camera preview */}
        <CameraPreview
          showGuideOverlay
          style={{ flex: 1, minHeight: 160, borderRadius: 8 }}
        />

        {/* Cancel */}
        <button
          id="cancel-pairing-btn"
          className="btn btn-ghost"
          onClick={handleCancel}
          style={{ width: '100%' }}
        >
          {t('alignment.cancel')}
        </button>
      </div>
    </div>
  );
}
