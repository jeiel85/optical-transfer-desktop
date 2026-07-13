// Screen 3 — Verification (SAS Code Comparison)
import React, { useEffect } from 'react';
import { useNavigate } from 'react-router-dom';
import { useTranslation } from 'react-i18next';
import { useAppStore } from '../store/appStore';
import { api } from '../lib/api';

export function VerificationScreen() {
  const { t } = useTranslation();
  const navigate = useNavigate();
  const session = useAppStore((s) => s.session);
  const sasCode = session?.sasCode ?? '------';

  // Auto-navigate when session becomes established
  useEffect(() => {
    if (session?.state === 'Established') {
      navigate('/session');
    } else if (!session || session.state === 'Closed' || session.state === 'Idle') {
      navigate('/');
    }
  }, [session, navigate]);

  async function handleConfirm() {
    if (!session) return;
    const result = await api.confirmSas(session.pairingId, true);
    if (!result.ok) {
      // Error will be picked up by AppSnapshot error field
    }
  }

  async function handleCancel() {
    if (!session) return;
    await api.confirmSas(session.pairingId, false);
    await api.disconnect('sas_mismatch');
    navigate('/');
  }

  // Format SAS as grouped digits "123 456"
  const formatted = sasCode.replace(/(\d{3})(\d{3})/, '$1 $2');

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
      {/* Shield icon */}
      <div style={{
        width: 80, height: 80, borderRadius: 24,
        background: 'var(--accent-muted)',
        border: '1px solid var(--border-accent)',
        display: 'flex', alignItems: 'center', justifyContent: 'center',
      }}>
        <svg width="40" height="40" viewBox="0 0 24 24" fill="none" stroke="var(--accent-bright)" strokeWidth="1.8">
          <path d="M12 22s8-4 8-10V5l-8-3-8 3v7c0 6 8 10 8 10z"/>
          <polyline points="9 12 11 14 15 10"/>
        </svg>
      </div>

      <div style={{ textAlign: 'center', maxWidth: 440 }}>
        <h2>{t('verification.title')}</h2>
        <p className="text-secondary" style={{ marginTop: 8 }}>
          {t('verification.instruction')}
        </p>
      </div>

      {/* SAS Code display */}
      <div className="card" style={{
        textAlign: 'center',
        padding: '32px 48px',
        background: 'linear-gradient(135deg, var(--bg-elevated), var(--bg-overlay))',
        border: '1px solid var(--border-accent)',
        boxShadow: 'var(--accent-glow)',
      }}>
        <p className="text-secondary text-sm" style={{ marginBottom: 12, textTransform: 'uppercase', letterSpacing: '0.1em' }}>
          {t('verification.codeLabel')}
        </p>
        {/* Accessible: aria-label reads as six digits */}
        <div
          aria-label={`Verification code: ${sasCode.split('').join(' ')}`}
          role="text"
          style={{
            fontFamily: 'var(--font-mono)',
            fontSize: 52,
            fontWeight: 700,
            letterSpacing: '0.15em',
            color: 'var(--accent-bright)',
            lineHeight: 1,
          }}
        >
          {formatted}
        </div>
      </div>

      {/* Instructions */}
      <div style={{ textAlign: 'center', maxWidth: 380 }}>
        <p style={{ color: 'var(--success)', fontSize: 14, fontWeight: 500, marginBottom: 8 }}>
          ✓ {t('verification.match')}
        </p>
        <p className="text-tertiary text-sm">
          {t('verification.mismatch')}
        </p>
      </div>

      {/* Actions */}
      <div style={{ display: 'flex', gap: 12, width: '100%', maxWidth: 440 }}>
        <button
          id="sas-cancel-btn"
          className="btn btn-danger"
          onClick={handleCancel}
          style={{ flex: 1 }}
        >
          {t('verification.cancelBtn')}
        </button>
        <button
          id="sas-confirm-btn"
          className="btn btn-primary"
          onClick={handleConfirm}
          style={{ flex: 2 }}
        >
          {t('verification.confirmBtn')}
        </button>
      </div>

      <p className="text-xs" style={{ color: 'var(--warning)', fontWeight: 500 }}>
        ⚠ {t('verification.warning')}
      </p>
    </div>
  );
}
