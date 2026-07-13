// Screen 5 — Incoming Batch Review
import React, { useState } from 'react';
import { useNavigate } from 'react-router-dom';
import { useTranslation } from 'react-i18next';
import { useAppStore } from '../store/appStore';
import { api, formatBytes } from '../lib/api';
import type { SettingsDto } from '../types/ipc';

export function BatchReviewScreen() {
  const { t } = useTranslation();
  const navigate = useNavigate();
  const { pendingOffer, settings } = useAppStore();
  const [destination, setDestination] = useState(settings?.destinationDir ?? '');
  const [collision, setCollision] = useState<SettingsDto['collisionPolicy']>(
    settings?.collisionPolicy ?? 'Ask'
  );
  const [busy, setBusy] = useState(false);

  if (!pendingOffer) {
    navigate('/session');
    return null;
  }

  async function handleAccept() {
    if (!pendingOffer) return;
    setBusy(true);
    try {
      await api.respondOffer(pendingOffer.batchId, true, destination);
      navigate('/transfer');
    } finally {
      setBusy(false);
    }
  }

  async function handleReject() {
    if (!pendingOffer) return;
    await api.respondOffer(pendingOffer.batchId, false, '');
    navigate('/session');
  }

  return (
    <div className="animate-fade-in" style={{
      display: 'flex',
      flexDirection: 'column',
      height: '100%',
      padding: 24,
      gap: 20,
    }}>
      <div>
        <h2>{t('batchReview.title')}</h2>
        <p className="text-secondary" style={{ marginTop: 4 }}>
          {t('batchReview.from')}: <strong>{pendingOffer.senderLabel}</strong>
        </p>
      </div>

      {/* File list */}
      <div className="card" style={{ flex: 1, overflow: 'auto', display: 'flex', flexDirection: 'column', gap: 8 }}>
        <p className="font-medium text-sm text-secondary" style={{ marginBottom: 4 }}>
          {t('batchReview.files')} ({pendingOffer.files.length})
        </p>
        {pendingOffer.files.map((f) => (
          <div key={f.fileId} style={{
            display: 'flex', justifyContent: 'space-between', alignItems: 'center',
            padding: '8px 12px',
            background: 'var(--bg-elevated)',
            borderRadius: 8,
          }}>
            <div style={{ display: 'flex', alignItems: 'center', gap: 10 }}>
              <FileIcon />
              <span className="truncate" style={{ maxWidth: 340, fontSize: 14 }}>{f.name}</span>
            </div>
            <span className="text-secondary text-sm">{formatBytes(f.sizeBytes)}</span>
          </div>
        ))}

        <div className="divider" />

        <div style={{ display: 'flex', justifyContent: 'space-between' }}>
          <span className="text-secondary text-sm">{t('batchReview.totalSize')}</span>
          <span className="font-semibold">{formatBytes(pendingOffer.totalBytes)}</span>
        </div>
      </div>

      {/* Settings row */}
      <div style={{ display: 'grid', gridTemplateColumns: '1fr 1fr', gap: 12 }}>
        <div>
          <label className="text-sm font-medium" style={{ display: 'block', marginBottom: 6 }}>
            {t('batchReview.destination')}
          </label>
          <div style={{ display: 'flex', gap: 6 }}>
            <input
              id="batch-destination-input"
              type="text"
              className="input"
              value={destination}
              onChange={(e) => setDestination(e.target.value)}
              readOnly
            />
            <button className="btn btn-secondary btn-sm" style={{ flexShrink: 0 }}>
              {t('batchReview.destinationBrowse')}
            </button>
          </div>
        </div>
        <div>
          <label className="text-sm font-medium" style={{ display: 'block', marginBottom: 6 }}>
            {t('batchReview.collision')}
          </label>
          <select
            id="collision-policy-select"
            className="input select"
            value={collision}
            onChange={(e) => setCollision(e.target.value as SettingsDto['collisionPolicy'])}
          >
            <option value="Ask">{t('batchReview.collisionAsk')}</option>
            <option value="Rename">{t('batchReview.collisionRename')}</option>
            <option value="Reject">{t('batchReview.collisionReject')}</option>
          </select>
        </div>
      </div>

      {/* Action buttons */}
      <div style={{ display: 'flex', gap: 12 }}>
        <button
          id="batch-reject-btn"
          className="btn btn-danger"
          onClick={handleReject}
          style={{ flex: 1 }}
        >
          {t('batchReview.reject')}
        </button>
        <button
          id="batch-accept-btn"
          className="btn btn-primary btn-lg"
          onClick={handleAccept}
          disabled={busy || !destination}
          style={{ flex: 2 }}
        >
          {t('batchReview.accept')}
        </button>
      </div>
    </div>
  );
}

function FileIcon() {
  return (
    <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="var(--text-secondary)" strokeWidth="2">
      <path d="M13 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V9z"/>
      <polyline points="13 2 13 9 20 9"/>
    </svg>
  );
}
