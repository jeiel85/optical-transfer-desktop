// QR Canvas Renderer — pixel-perfect, no CSS scaling, no smoothing
// Follows spec §6: compute module_px from logical size × devicePixelRatio
import React, { useRef, useEffect, useCallback } from 'react';

interface QrRendererProps {
  matrix: Uint8Array;          // Flat row-major bit matrix (1=dark, 0=light)
  modules: number;             // Side length in modules
  displayToken: string | null;
  onPresented?: (token: string) => void;
  className?: string;
  minModulePx?: number;        // Reject below this (spec: trigger profile downgrade)
}

export function QrRenderer({
  matrix,
  modules,
  displayToken,
  onPresented,
  className,
  minModulePx = 2,
}: QrRendererProps) {
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const containerRef = useRef<HTMLDivElement>(null);
  const frameRef = useRef<number>(0);

  const paint = useCallback(() => {
    const canvas = canvasRef.current;
    const container = containerRef.current;
    if (!canvas || !container || !matrix.length) return;

    const dpr = window.devicePixelRatio || 1;
    const logicalSize = Math.min(container.clientWidth, container.clientHeight);
    const modulePx = Math.floor((logicalSize * dpr) / modules);

    if (modulePx < minModulePx) {
      // Signal profile downgrade needed — just don't render
      return;
    }

    const px = modulePx * modules;
    canvas.width = px;
    canvas.height = px;
    canvas.style.width = `${px / dpr}px`;
    canvas.style.height = `${px / dpr}px`;

    const ctx = canvas.getContext('2d');
    if (!ctx) return;

    // Disable all smoothing — pixel-perfect required
    ctx.imageSmoothingEnabled = false;

    // Fill background white
    ctx.fillStyle = '#ffffff';
    ctx.fillRect(0, 0, px, px);

    // Draw modules
    ctx.fillStyle = '#000000';
    for (let row = 0; row < modules; row++) {
      for (let col = 0; col < modules; col++) {
        if (matrix[row * modules + col] === 1) {
          ctx.fillRect(col * modulePx, row * modulePx, modulePx, modulePx);
        }
      }
    }

    // Signal display_presented on next animation frame
    if (displayToken && onPresented) {
      frameRef.current = requestAnimationFrame(() => {
        onPresented(displayToken);
      });
    }
  }, [matrix, modules, displayToken, onPresented, minModulePx]);

  // Repaint whenever matrix, token, or window size changes
  useEffect(() => {
    paint();
    const observer = new ResizeObserver(paint);
    if (containerRef.current) observer.observe(containerRef.current);
    return () => {
      observer.disconnect();
      cancelAnimationFrame(frameRef.current);
    };
  }, [paint]);

  return (
    <div
      ref={containerRef}
      className={className}
      style={{
        display: 'flex',
        alignItems: 'center',
        justifyContent: 'center',
        background: '#fff',
        borderRadius: 8,
        overflow: 'hidden',
      }}
      role="img"
      aria-label="Optical link pairing code"
    >
      <canvas
        ref={canvasRef}
        style={{ display: 'block', imageRendering: 'pixelated' }}
      />
    </div>
  );
}
