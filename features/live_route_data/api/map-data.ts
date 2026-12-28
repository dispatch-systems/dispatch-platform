import { useEffect, useState } from 'react';
import { api } from '../../../core/shell/frontend/runtime/api.js';
import { picture } from '../../../core/shell/frontend/runtime/transfer.js';
import type { MapOverlay } from './index.js';

const root = '/api/dsp/live-routes/map-data/';

// The containing page is keyed by DSP view. Never put the descriptor or its
// tiles in the shared dashboard cache, even for a freshly revisited area.
export function useMapOverlay(base: string | null) {
  const [current, setCurrent] = useState<MapOverlay | null>(null);
  useEffect(() => {
    if (!base) return;
    let pending: AbortController | undefined;
    const refresh = () => {
      pending?.abort();
      if (document.hidden || !navigator.onLine) return;
      const controller = new AbortController();
      pending = controller;
      void api<MapOverlay | null>(
        root + 'current',
        undefined,
        AbortSignal.any([controller.signal, AbortSignal.timeout(8000)]),
      )
        .then((next) => {
          if (controller.signal.aborted) return;
          setCurrent((old) => (old?.version === next?.version ? old : next));
        })
        .catch(() => {
          if (!controller.signal.aborted) setCurrent(null);
        });
    };
    refresh();
    const interval = setInterval(refresh, 5 * 60_000);
    document.addEventListener('visibilitychange', refresh);
    window.addEventListener('online', refresh);
    return () => {
      clearInterval(interval);
      pending?.abort();
      document.removeEventListener('visibilitychange', refresh);
      window.removeEventListener('online', refresh);
    };
  }, [base]);
  return current?.base === base ? current : null;
}

export async function overlayTile(
  version: string,
  z: 14 | 15,
  x: number,
  y: number,
  signal: AbortSignal,
) {
  const file = await picture(root + version + '/' + z + '/' + x + '/' + y, signal);
  if (!file.size) return new ArrayBuffer(0);
  return new Response(file.stream().pipeThrough(new DecompressionStream('gzip'))).arrayBuffer();
}
