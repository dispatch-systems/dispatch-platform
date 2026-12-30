import { connected, connectivity } from '../../../../core/shell/frontend/runtime/connectivity.js';
import type { Map as Scene } from 'maplibre-gl';
import { useEffect, useState, type RefObject } from 'react';
import { currentOverlay } from '../../api/client.js';
import type { MapOverlay } from '../../api/index.js';

// The containing page is keyed by DSP view. Never put the descriptor or its
// tiles in the shared dashboard cache, even for a freshly revisited area.
export function useMapOverlay(base: string | null, map: RefObject<Scene | null>) {
  const [current, setCurrent] = useState<MapOverlay | null>(null);
  useEffect(() => {
    const scene = map.current;
    if (!base || !scene) return;
    let last = '';
    let pending: AbortController | undefined;
    const update = (force: boolean) => {
      if (scene.getZoom() < 12) return;
      const { lng, lat } = scene.getCenter().wrap();
      const part = (n: number) =>
        Math.max(0, Math.min(1023, Math.floor(n)))
          .toString(16)
          .padStart(4, '0');
      const block =
        part(((lng + 180) / 360) * 1024) +
        part((1 - Math.asinh(Math.tan((lat * Math.PI) / 180)) / Math.PI) * 512);
      if (!force && last === block) return;
      pending?.abort();
      if (document.hidden || !connected()) return;
      const controller = new AbortController();
      pending = controller;
      last = block;
      void currentOverlay(AbortSignal.any([controller.signal, AbortSignal.timeout(8000)]), block)
        .then((next) => {
          if (controller.signal.aborted) return;
          setCurrent((old) => (old?.version === next?.version ? old : next));
        })
        .catch(() => {
          if (!controller.signal.aborted) {
            last = '';
            setCurrent(null);
          }
        });
    };
    const refresh = () => update(true);
    const moved = () => update(false);
    scene.on('moveend', moved);
    refresh();
    const interval = setInterval(refresh, 5 * 60_000);
    document.addEventListener('visibilitychange', refresh);
    connectivity.addEventListener('online', refresh);
    return () => {
      scene.off('moveend', moved);
      clearInterval(interval);
      pending?.abort();
      document.removeEventListener('visibilitychange', refresh);
      connectivity.removeEventListener('online', refresh);
    };
  }, [base, map]);
  return current?.base === base ? current : null;
}
