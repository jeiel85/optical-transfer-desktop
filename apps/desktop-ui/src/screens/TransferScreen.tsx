// Screen 6 — Transfer View (per-stream progress + link quality panel)
import React from 'react';
import { useNavigate } from 'react-router-dom';
import { useTranslation } from 'react-i18next';
import { useAppStore } from '../store/appStore';
import { api, formatBytes, formatEta } from '../lib/api';
import { LinkQualityBars } from '../components/LinkQuality';
import type { TransferRowDto } from '../types/ipc';

export function TransferScreen() {
  const { t } = useTranslation();
  const navigate = useNavigate();
  const { transfers, linkMetrics, session } = useAppStore();

  // Redirect when all done
  React.useEffect(() => {
    if (transfers.length > 0 && transfers.every((tx) => tx.state === 'Completed')) {
      navigate('/completion');
    }
  }, [transfers, navigate]);

  React.useEffect(() => {
    if (session?.state === 'Suspended') navigate('/interruption');
  }, [session, navigate]);

  return (
    <div className="animate-fade-in" style={{
      display: 'grid',
      gridTemplateRows: '1fr auto',
      height: '100%',
      padding: 20,
      gap: 16,
    }}>
      {/* Transfer rows */}
      <div style={{ overflow: 'auto', display: 'flex', flexDirection: 'column', gap: 10 }}>
        <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between', marginBottom: 4 }}>
          <h3>{t('transfer.title')}</h3>
          <LinkQualityBars metrics={linkMetrics} />
        </div>

        {transfers.map((tx) => (
          <FullTransferRow key={tx.transferId} tx={tx} />
        ))}
      </div>

      {/* Link status panel */}
      {linkMetrics && (
        <div className="panel" style={{
          display: 'grid',
          gridTemplateColumns: 'repeat(4, 1fr)',
          gap: 12,
          padding: '12px 20px',
        }}>
          <MetricCell label={t('transfer.linkPanel')} value={`${Math.round((linkMetrics.qualityScore ?? 0) * 100)}%`} />
          <MetricCell label="Frame Rate" value={`${linkMetrics.frameRateHz.toFixed(0)} fps`} />
          <MetricCell label="Symbol Error" value={`${(linkMetrics.symbolErrorRate * 100).toFixed(1)}%`} />
          <MetricCell label="RTT" value={linkMetrics.rttMs != null ? `${linkMetrics.rttMs} ms` : '—'} />
        </div>
      )}
    </div>
  );
}

function FullTransferRow({ tx }: { tx: TransferRowDto }) {
  const { t } = useTranslation();
  const pct = tx.fileSizeBytes > 0
    ? Math.min(100, (tx.verifiedBytes / tx.fileSizeBytes) * 100)
    : 0;

  const stateKey = tx.state.toLowerCase();
  const isBusy = tx.state === 'Sending' || tx.state === 'Receiving';

  async function handlePause() { await api.pauseTransfer(tx.transferId); }
  async function handleResume() { await api.resumeTransfer(tx.transferId); }
  async function handleCancel() { await api.cancelTransfer(tx.transferId); }

  return (
    <div className="card" style={{ display: 'flex', flexDirection: 'column', gap: 12 }}>
      <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center' }}>
        <div style={{ display: 'flex', alignItems: 'center', gap: 10 }}>
          <DirectionIcon direction={tx.direction} />
          <div>
            <p className="font-medium truncate" style={{ maxWidth: 400, fontSize: 14 }}>
              {tx.fileName}
            </p>
            <p className="text-secondary text-xs">
              {formatBytes(tx.verifiedBytes)} / {formatBytes(tx.fileSizeBytes)}
            </p>
          </div>
        </div>
        <div style={{ display: 'flex', gap: 8, alignItems: 'center' }}>
          <span className="text-secondary text-sm">{formatBytes(tx.speedBytesPerSec)}/s</span>
          {formatEta(tx.etaSecs) !== '—' && (
            <span className="text-secondary text-sm">{formatEta(tx.etaSecs)}</span>
          )}
          {/* Controls */}
          {isBusy && (
            <button
              id={`pause-${tx.transferId}`}
              className="btn btn-secondary btn-sm"
              onClick={handlePause}
              aria-label={t('transfer.pause')}
            >
              ⏸
            </button>
          )}
          {tx.state === 'Paused' && (
            <button
              id={`resume-${tx.transferId}`}
              className="btn btn-secondary btn-sm"
              onClick={handleResume}
              aria-label={t('transfer.resume')}
            >
              ▶
            </button>
          )}
          {tx.state !== 'Completed' && tx.state !== 'Failed' && (
            <button
              id={`cancel-${tx.transferId}`}
              className="btn btn-ghost btn-sm"
              onClick={handleCancel}
              aria-label={t('transfer.cancel')}
              style={{ color: 'var(--error)' }}
            >
              ✕
            </button>
          )}
        </div>
      </div>

      {/* Tri-color progress bar */}
      <div style={{ display: 'flex', flexDirection: 'column', gap: 4 }}>
        <div className="progress-track">
          <div
            className={`progress-fill ${tx.state === 'Completed' ? 'verified' : tx.state === 'Failed' ? 'error' : ''}`}
            style={{ width: `${pct}%` }}
          />
        </div>
        <div style={{ display: 'flex', justifyContent: 'space-between' }}>
          <span className="text-tertiary text-xs">{pct.toFixed(1)}%</span>
          <span className={`badge badge-${tx.state === 'Completed' ? 'success' : tx.state === 'Failed' ? 'error' : 'info'}`}>
            {t(`transfer.${stateKey}` as Parameters<typeof t>[0])}
          </span>
        </div>
      </div>
    </div>
  );
}

function DirectionIcon({ direction }: { direction: 'outgoing' | 'incoming' }) {
  const color = direction === 'outgoing' ? 'var(--accent-primary)' : 'var(--success)';
  return (
    <div style={{
      width: 32, height: 32, borderRadius: 8,
      background: direction === 'outgoing' ? 'var(--accent-muted)' : 'var(--success-muted)',
      display: 'flex', alignItems: 'center', justifyContent: 'center',
    }}>
      <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke={color} strokeWidth="2.5">
        {direction === 'outgoing'
          ? <><polyline points="17 8 12 3 7 8"/><line x1="12" y1="3" x2="12" y2="15"/></>
          : <><polyline points="7 16 12 21 17 16"/><line x1="12" y1="9" x2="12" y2="21"/></>}
      </svg>
    </div>
  );
}

function MetricCell({ label, value }: { label: string; value: string }) {
  return (
    <div style={{ textAlign: 'center' }}>
      <p className="text-tertiary text-xs">{label}</p>
      <p className="font-semibold text-sm text-mono" style={{ marginTop: 2 }}>{value}</p>
    </div>
  );
}
