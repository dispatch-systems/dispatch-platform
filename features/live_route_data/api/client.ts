import { useCallback, useEffect, useMemo, useState } from 'react';
import { longPoll } from '../../../core/shell/frontend/runtime/long-poll.js';
import { messageOf } from '../../../core/shell/frontend/lib/errors.js';
import { api, ApiError } from '../../../core/shell/frontend/runtime/api.js';
import { picture } from '../../../core/shell/frontend/runtime/transfer.js';
import { useData } from '../../../core/shell/frontend/runtime/data-reads.js';
import { applyDetail } from './detail.js';
import type {
  LiveRouteDetail,
  LiveRoutePatch,
  LiveRoutes,
  LiveUpdates,
  LiveStopDetails,
  MapOverlay,
} from './index.js';

const fleet = '/api/dsp/live-routes';

// Never put locations, addresses or tracking numbers into the dashboard's session cache.
// The server owns the DSP's read cadence. Hidden tabs don't keep a route open.
function applyPositions(current: LiveRoutes, update: LiveUpdates): LiveRoutes {
  if (update.fleet) return update.fleet;
  if (update.cursor === current.cursor) return current;
  const points = new Map(update.positions.map((p) => [p.id, p]));
  return {
    ...current,
    cursor: update.cursor,
    drivers: current.drivers.map((d) => {
      const p = points.get(d.id);
      if (
        !p ||
        (p.positionAt === d.positionAt &&
          p.position?.latitude === d.position?.latitude &&
          p.position?.longitude === d.position?.longitude)
      )
        return d;
      return { ...d, position: p.position, positionAt: p.positionAt };
    }),
  };
}

// A busy wait pool or an older proxy must still allow the ordinary snapshot to work.
function nextSnapshot(signal: AbortSignal) {
  return new Promise<void>((resolve) => {
    const timer = setTimeout(resolve, 30_000);
    signal.addEventListener(
      'abort',
      () => {
        clearTimeout(timer);
        resolve();
      },
      { once: true },
    );
  });
}

export type FleetView = LiveRoutes & { active: AbortSignal };

export function useFleet() {
  const [data, setData] = useState<FleetView>();
  const [error, setError] = useState('');
  useEffect(() => {
    let current: LiveRoutes | undefined;
    let active = new AbortController();
    let snapshot = true;
    let fallback = false;
    let expire: ReturnType<typeof setTimeout> | undefined;
    const clear = () => {
      clearTimeout(expire);
      current = undefined;
      setData(undefined);
    };
    const poll = longPoll(
      async (signal) => {
        const previous = current;
        if (snapshot || !current?.cursor) {
          const result = await api<LiveRoutes>(fleet, undefined, signal);
          if (signal.aborted) return;
          current = result;
          snapshot = false;
        } else {
          const update = await api<LiveUpdates>(
            '/api/dsp/live-route-updates?after=' + encodeURIComponent(current.cursor),
            undefined,
            AbortSignal.any([signal, AbortSignal.timeout(45_000)]),
          );
          if (signal.aborted || !current) return;
          current = applyPositions(current, update);
          fallback = false;
        }
        if (current !== previous) setData({ ...current, active: active.signal });
        setError('');
        clearTimeout(expire);
        // A lost connection must not leave a frozen map on screen indefinitely.
        expire = setTimeout(() => {
          clear();
          setError('Route unavailable.');
        }, 90_000);
        if (!current.cursor || fallback) await nextSnapshot(signal);
      },
      (cause, stopped) => {
        if (stopped || (cause instanceof ApiError && cause.status === 404 && snapshot)) clear();
        if (!current) setError(messageOf(cause));
        fallback = true;
        snapshot = true;
      },
    );
    const resume = () => {
      poll.pause();
      // Invalidate the old detail loader before useData handles this event.
      // The immediate snapshot checks the assignment without waiting for a GPS change.
      active.abort();
      if (document.hidden || !navigator.onLine) return;
      active = new AbortController();
      snapshot = true;
      fallback = false;
      void poll.listen();
    };
    document.addEventListener('visibilitychange', resume, true);
    window.addEventListener('online', resume, true);
    window.addEventListener('offline', resume, true);
    resume();
    return () => {
      active.abort();
      poll.dispose();
      clearTimeout(expire);
      document.removeEventListener('visibilitychange', resume, true);
      window.removeEventListener('online', resume, true);
      window.removeEventListener('offline', resume, true);
    };
  }, []);
  return { data, error };
}

// This base belongs only to one opening in one mounted map. The server still
// checks membership, permission and assignment on each incremental read.
function detailReader(path: string, id: string | undefined) {
  let previous: LiveRouteDetail | undefined;
  return async (signal: AbortSignal) => {
    const base = previous;
    const url = base?.cursor ? path + '&after=' + encodeURIComponent(base.cursor) : path;
    const answer = await api<LiveRouteDetail | LiveRoutePatch>(url, undefined, signal);
    let detail = answer && 'stops' in answer ? answer : base && applyDetail(base, answer);
    if (!detail && base?.cursor && !signal.aborted) {
      detail = await api<LiveRouteDetail>(path, undefined, signal);
    }
    if (!detail || detail.id !== id || !Array.isArray(detail.stops))
      throw new Error('Route unavailable.');
    if (!signal.aborted) previous = detail;
    return detail;
  };
}

export function useRoute(
  id: string | undefined,
  assignment: number | undefined,
  updatedAt: number | null,
  opening: number,
  active: AbortSignal,
) {
  const path = id ? fleet + '/' + encodeURIComponent(id) + '?assignment=' + assignment : '';
  const scope = path + '@' + opening;
  const reader = useMemo(() => detailReader(path, id), [path, id, opening]);
  const load = useCallback(
    async (signal: AbortSignal) => {
      const request = AbortSignal.any([active, signal]);
      request.throwIfAborted();
      const detail = await reader(request);
      request.throwIfAborted();
      return detail;
    },
    [active, reader],
  );
  return useData<LiveRouteDetail>(path, -1, String(updatedAt), scope, false, load);
}
export function fetchStopDetails(
  routeId: string,
  stopId: string,
  assignment: number,
  signal?: AbortSignal,
): Promise<LiveStopDetails> {
  const path = fleet + '/' + encodeURIComponent(routeId) + '/stops/' + encodeURIComponent(stopId);
  return api<LiveStopDetails>(path + '?assignment=' + assignment, undefined, signal);
}

// The binary response uses the same active DSP view and session as the roster.
async function mapTile(path: string, signal: AbortSignal) {
  const file = await picture(path, signal);
  if (!file.size) return new ArrayBuffer(0);
  return new Response(file.stream().pipeThrough(new DecompressionStream('gzip'))).arrayBuffer();
}

export function fetchAddressTile(version: string, x: number, y: number, signal: AbortSignal) {
  return mapTile(fleet + '/addresses/' + version + '/' + x + '/' + y, signal);
}

const additions = fleet + '/map-data/';

export function currentOverlay(signal: AbortSignal) {
  return api<MapOverlay | null>(additions + 'current', undefined, signal);
}

export function overlayTile(
  version: string,
  z: 14 | 15,
  x: number,
  y: number,
  signal: AbortSignal,
) {
  return mapTile(additions + version + '/' + z + '/' + x + '/' + y, signal);
}
