import { useEffect, useState } from 'react';
import { currentOverlay } from '../../api/client.js';
import type { MapOverlay } from '../../api/index.js';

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
      void currentOverlay(AbortSignal.any([controller.signal, AbortSignal.timeout(8000)]))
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
