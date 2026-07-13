// Screen 4 — Session Home
import React, { useRef } from 'react';
import { useNavigate } from 'react-router-dom';
import { useTranslation } from 'react-i18next';
import { useAppStore } from '../store/appStore';
import { api, formatBytes, formatDuration } from '../lib/api';
import { LinkQualityBars } from '../components/LinkQuality';

export function SessionHomeScreen() {
  const { t } = useTranslation();
  const navigate = useNavigate();
  const { session, transfers, pendingOffer, linkMetrics } = useAppStore();
  const fileInputRef = useRef<HTMLInputElement>(null);

  async function handleSendFiles() {
    // Open native file picker — in Tauri, we'd use dialog plugin
    fileInputRef.current?.click();
  }

  async function handleDisconnect() {
    await api.disconnect('user_request');
    navigate('/');
  }

  // Navigate when interruption / pending offer detected
  React.useEffect(() => {
    if (session?.state === 'Suspended') navigate('/interruption');
    if (session?.state === 'Idle' || session?.state === 'Closed') navigate('/');
    if (pendingOffer) navigate('/batch-review');
  }, [session, pendingOffer, navigate]);

  return (
    <div className="animate-fade-in" style={{
      display: 'grid',
      gridTemplateRows: 'auto 1fr auto',
      height: '100%',
      padding: 20,
      gap: 16,
    }}>
      {/* Header bar */}
      <div style={{
        display: 'flex',
        alignItems: 'center',
        justifyContent: 'space-between',
        padding: '12px 16px',
        background: 'var(--bg-surface)',
        borderRadius: 12,
        border: '1px solid var(--border-subtle)',
      }}>
        <div style={{ display: 'flex', alignItems: 'center', gap: 12 }}>
          {/* Verified badge */}
          <div style={{
            width: 36, height: 36, borderRadius: 10,
            background: 'var(--success-muted)',
            display: 'flex', alignItems: 'center', justifyContent: 'center',
          }}>
            <svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="var(--success)" strokeWidth="2.5">
              <path d="M12 22s8-4 8-10V5l-8-3-8 3v7c0 6 8 10 8 10z"/>
              <polyline points="9 12 11 14 15 10"/>
            </svg>
          </div>
          <div>
            <p className="font-semibold" style={{ fontSize: 15 }}>
              {session?.peerLabel ?? t('sessionHome.peer')}
            </p>
            <p className="text-secondary text-xs">
              {t('sessionHome.verified')} · {formatDuration(session?.durationSecs ?? 0)}
            </p>
          </div>
        </div>

        <div style={{ display: 'flex', alignItems: 'center', gap: 16 }}>
          <LinkQualityBars metrics={linkMetrics} />
          <button
            id="disconnect-btn"
            className="btn btn-ghost btn-sm"
            onClick={handleDisconnect}
            style={{ color: 'var(--error)' }}
          >
            {t('sessionHome.disconnect')}
          </button>
        </div>
      </div>

      {/* Transfer list */}
      <div style={{ overflow: 'auto', display: 'flex', flexDirection: 'column', gap: 8 }}>
        {transfers.length === 0 ? (
          <div style={{
            flex: 1, display: 'flex', flexDirection: 'column',
            alignItems: 'center', justifyContent: 'center', gap: 12,
            color: 'var(--text-tertiary)', fontSize: 14,
          }}>
            <svg width="48" height="48" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.2" opacity="0.4">
              <path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4"/>
              <polyline points="17 8 12 3 7 8"/>
              <line x1="12" y1="3" x2="12" y2="15"/>
            </svg>
            <p>{t('sessionHome.noTransfers')}</p>
          </div>
        ) : (
          transfers.map((tx) => (
            <TransferRow key={tx.transferId} transfer={tx} />
          ))
        )}
      </div>

      {/* Action bar */}
      <div style={{ display: 'flex', gap: 12 }}>
        <button
          id="send-files-btn"
          className="btn btn-primary btn-lg"
          onClick={handleSendFiles}
          style={{ flex: 1 }}
        >
          <svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2">
            <polyline points="17 8 12 3 7 8"/>
            <line x1="12" y1="3" x2="12" y2="15"/>
            <path d="M3 15v4a2 2 0 0 0 2 2h14a2 2 0 0 0 2-2v-4"/>
          </svg>
          {t('sessionHome.sendFiles')}
        </button>
      </div>
    </div>
  );
}

function TransferRow({ transfer }: { transfer: ReturnType<typeof useAppStore>['transfers'][0] }) {
  const { t } = useTranslation();
  const pct = transfer.fileSizeBytes > 0
    ? Math.min(100, (transfer.verifiedBytes / transfer.fileSizeBytes) * 100)
    : 0;
  const stateColor = transfer.state === 'Completed' ? 'success'
    : transfer.state === 'Failed' ? 'error'
    : 'default';

  return (
    <div className="panel" style={{ display: 'flex', flexDirection: 'column', gap: 8 }}>
      <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between' }}>
        <p className="font-medium truncate" style={{ maxWidth: '60%', fontSize: 14 }}>
          {transfer.direction === 'outgoing' ? '↑' : '↓'} {transfer.fileName}
        </p>
        <div style={{ display: 'flex', gap: 8, alignItems: 'center', flexShrink: 0 }}>
          <span className="text-secondary text-xs">
            {formatBytes(transfer.speedBytesPerSec)}/s
          </span>
          <span className={`badge badge-${stateColor === 'default' ? 'info' : stateColor}`}>
            {t(`transfer.${transfer.state.toLowerCase()}`)}
          </span>
        </div>
      </div>
      <div className="progress-track">
        <div
          className={`progress-fill ${stateColor}`}
          style={{ width: `${pct}%` }}
        />
      </div>
      <div style={{ display: 'flex', justifyContent: 'space-between' }}>
        <span className="text-tertiary text-xs">
          {formatBytes(transfer.verifiedBytes)} / {formatBytes(transfer.fileSizeBytes)}
        </span>
        {transfer.etaSecs !== null && (
          <span className="text-tertiary text-xs">ETA {transfer.etaSecs}s</span>
        )}
      </div>
    </div>
  );
}
