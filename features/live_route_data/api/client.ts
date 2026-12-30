import {
  buckets,
  type Lookups,
  type Survey,
  type Areas,
  type Block,
  type Place,
  type Cell,
} from './history.js';
import { useCallback, useEffect, useMemo, useState } from 'react';
import { longPoll } from '../../../core/shell/frontend/runtime/long-poll.js';
import { messageOf } from '../../../core/shell/frontend/lib/errors.js';
import { api, ApiError } from '../../../core/shell/frontend/runtime/api.js';
import { picture } from '../../../core/shell/frontend/runtime/transfer.js';
import { useData } from '../../../core/shell/frontend/runtime/data-reads.js';
import { applyDetail, applyOverview, loadStop } from './detail.js';
import type {
  LiveDriver,
  LiveOverview,
  LiveMapRoute,
  LiveRouteDetail,
  LiveRoutePatch,
  LiveRoutes,
  LiveUpdates,
  LiveStopDetails,
  LiveStopPopup,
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
          p.lastKnown?.latitude === d.lastKnown?.latitude &&
          p.lastKnown?.longitude === d.lastKnown?.longitude &&
          p.position?.latitude === d.position?.latitude &&
          p.position?.longitude === d.position?.longitude)
      )
        return d;
      return { ...d, position: p.position, positionAt: p.positionAt, lastKnown: p.lastKnown };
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

export type FleetView = LiveRoutes & { active: AbortSignal; assignments: LiveDriver[] };

export type FleetMode = 'drivers' | 'all' | 'issues';

// Per mounted map, one base per view. A return to a view must still complete a fresh
// authorized read before rendering. No private data enters the dashboard cache.
function overviewBases(active: AbortSignal) {
  const bases = new Map<FleetMode, { snapshot: LiveOverview; at: number }>();
  return (mode: FleetMode, path: string) => {
    const token = {};
    const updates = new EventTarget();
    let shown: { snapshot: LiveOverview; token: object } | undefined;
    const read = async (signal: AbortSignal, updatedAt: number | null) => {
      const request = AbortSignal.any([active, signal]);
      request.throwIfAborted();
      const saved = bases.get(mode);
      const previous = saved && performance.now() - saved.at < 90_000 ? saved.snapshot : undefined;
      const prefix = mode === 'all' ? 'points:' : '';
      const url = previous ? path + '&since=' + encodeURIComponent(prefix + previous.cursor) : path;
      try {
        const fetchView = async (url: string) => {
          const answer = await api<LiveOverview>(url, undefined, request);
          request.throwIfAborted();
          if (answer.updatedAt !== updatedAt) throw new Error('Route unavailable.');
          return answer;
        };
        const answer = await fetchView(url);
        let snapshot = applyOverview(previous, answer);
        if (!snapshot && previous) snapshot = applyOverview(undefined, await fetchView(path));
        request.throwIfAborted();
        if (!snapshot) throw new Error('Route unavailable.');
        bases.set(mode, { snapshot, at: performance.now() });
        if (shown?.snapshot !== snapshot) shown = { snapshot, token };
        updates.dispatchEvent(new Event('refresh'));
        return shown;
      } catch (e) {
        if (!request.aborted) bases.clear();
        throw e;
      }
    };
    return { read, token, updates };
  };
}

export function useOverview(data: FleetView, mode: FleetMode, enabled: boolean) {
  const { updatedAt, active } = data;
  const path =
    enabled && !data.fixture && data.drivers.length ? '/api/dsp/live-route-stops?view=' + mode : '';
  const session = data.mapScope ?? updatedAt;
  const scope = path + '@' + session;
  const [filling, setFilling] = useState<string>();
  const bases = useMemo(() => overviewBases(active), [active, session]);
  const reader = useMemo(() => bases(mode, path), [mode, path, bases]);
  const read = useCallback(
    async (signal: AbortSignal) => {
      const result = await reader.read(signal, updatedAt);
      const { refreshing, loaded } = result.snapshot;
      setFilling(refreshing || loaded < data.assignments.length ? scope : undefined);
      return result;
    },
    [reader, updatedAt, data.assignments.length, scope],
  );
  const poll = mode === 'drivers' ? 30_000 : filling === scope ? 4_000 : 15_000;
  const result = useData(path, poll, undefined, scope, false, read);
  return {
    updates: reader.updates,
    data:
      path && !active.aborted && !result.error && result.data?.token === reader.token
        ? result.data.snapshot
        : undefined,
    error: result.error,
  };
}

// Refresh with successful overview reads, including a matching map cursor.
// ETA, tote and task membership can change without changing a single marker.
export function useStopPopup(
  data: FleetView,
  route: string,
  assignment: number,
  stop: string,
  updates: EventTarget,
  ready: boolean,
) {
  const { active, mapScope, updatedAt } = data;
  const request = useMemo(() => {
    if (!ready || !mapScope || updatedAt == null) return;
    const query = new URLSearchParams({
      view: 'stop',
      route,
      assignment: String(assignment),
      scope: mapScope,
      stop,
    });
    return { path: '/api/dsp/live-route-stops?' + query.toString(), active, updatedAt };
  }, [ready, route, assignment, stop, mapScope, updatedAt, active]);
  const [result, setResult] = useState<{ request: typeof request; popup: LiveStopPopup }>();
  useEffect(() => {
    if (!request || request.active.aborted) return;
    const controller = new AbortController();
    const signal = AbortSignal.any([request.active, controller.signal]);
    const clear = () => setResult(undefined);
    let pending = false;
    const load = async () => {
      if (signal.aborted || pending || document.hidden || !navigator.onLine) return;
      pending = true;
      try {
        const popup = await api<LiveStopPopup | null>(request.path, undefined, signal);
        if (signal.aborted) return;
        if (popup?.id === stop && popup.updatedAt === request.updatedAt)
          setResult({ request, popup });
        else clear();
      } catch {
        if (!signal.aborted) clear();
      } finally {
        pending = false;
      }
    };
    request.active.addEventListener('abort', clear, { once: true });
    const refresh = () => void load();
    updates.addEventListener('refresh', refresh);
    refresh();
    return () => {
      controller.abort();
      request.active.removeEventListener('abort', clear);
      updates.removeEventListener('refresh', refresh);
    };
  }, [request, updates, stop]);
  return request && !active.aborted && result?.request === request ? result.popup : undefined;
}

export function useFleet() {
  const [data, setData] = useState<FleetView>();
  const [error, setError] = useState('');
  useEffect(() => {
    let current: LiveRoutes | undefined;
    let assignments: LiveDriver[] = [];
    let active = new AbortController();
    let snapshot = true;
    let fallback = false;
    let expire: ReturnType<typeof setTimeout> | undefined;
    const clear = () => {
      clearTimeout(expire);
      current = undefined;
      assignments = [];
      setData(undefined);
    };
    const poll = longPoll(
      async (signal) => {
        const previous = current;
        if (snapshot || !current?.cursor) {
          const result = await api<LiveRoutes>(fleet, undefined, signal);
          if (signal.aborted) return;
          current = result;
          assignments = result.drivers;
          snapshot = false;
        } else {
          const update = await api<LiveUpdates>(
            '/api/dsp/live-route-updates?after=' + encodeURIComponent(current.cursor),
            undefined,
            AbortSignal.any([signal, AbortSignal.timeout(45_000)]),
          );
          if (signal.aborted || !current) return;
          current = applyPositions(current, update);
          if (update.fleet) assignments = update.fleet.drivers;
          fallback = false;
        }
        // GPS-only changes must not rebuild the entire fleet's stop map.
        if (current !== previous) setData({ ...current, assignments, active: active.signal });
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

function routePath(id: string, assignment: number | undefined) {
  return fleet + '/' + encodeURIComponent(id) + '?assignment=' + assignment;
}

// One speculative read per map at a time. Never retain completed answers here:
// a later click gets the server's current, permission-checked per-poll result.
function earlyRead(active: AbortSignal) {
  let pending:
    { path: string; controller: AbortController; answer: Promise<LiveRouteDetail> } | undefined;
  let next = 0;
  function cancel() {
    pending?.controller.abort();
    pending = undefined;
  }
  return {
    cancel,
    prepare: (driver: LiveDriver) => {
      if (
        active.aborted ||
        document.hidden ||
        !navigator.onLine ||
        pending ||
        performance.now() < next
      )
        return;
      const path = routePath(driver.id, driver.assignmentAt);
      const controller = new AbortController();
      const signal = AbortSignal.any([active, controller.signal]);
      next = performance.now() + 5000;
      const answer = api<LiveRouteDetail>(path, undefined, signal, 'low');
      pending = { path, controller, answer };
      const release = () => {
        if (pending?.controller === controller) pending = undefined;
      };
      void answer.then(release, release);
    },
    take(path: string, signal: AbortSignal) {
      const read = pending;
      if (!read || read.path !== path) {
        cancel();
        return;
      }
      pending = undefined;
      const abort = () => read.controller.abort();
      signal.addEventListener('abort', abort, { once: true });
      return read.answer.finally(() => signal.removeEventListener('abort', abort));
    },
  };
}

// This base belongs only to one opening in one mounted map. The server still
// checks membership, permission and assignment on each incremental read.
function detailReader(path: string, id: string | undefined) {
  let previous: LiveRouteDetail | undefined;
  return async (signal: AbortSignal, early: ReturnType<typeof earlyRead>) => {
    const base = previous;
    const url = base?.cursor ? path + '&after=' + encodeURIComponent(base.cursor) : path;
    const answer = await (early.take(url, signal) ??
      api<LiveRouteDetail | LiveRoutePatch>(url, undefined, signal));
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

// Let a fast detail win without any extra request. Slow opens can use a saved
// projection while the authorized itinerary is in flight. Never issue a second detail read.
function useOpening(
  id: string | undefined,
  assignment: number | undefined,
  scope: string | undefined,
  opening: number,
  active: AbortSignal,
  waiting: boolean,
) {
  const key = useMemo(() => ({}), [id, assignment, scope, opening, active, waiting]);
  const [result, setResult] = useState<{ key: object; route: LiveMapRoute }>();
  useEffect(() => {
    if (!waiting || !id || assignment == null || !scope || active.aborted) {
      setResult(undefined);
      return;
    }
    const controller = new AbortController();
    const signal = AbortSignal.any([controller.signal, active]);
    const timer = setTimeout(() => {
      if (signal.aborted || document.hidden) return;
      const query = new URLSearchParams({
        view: 'route',
        route: id,
        assignment: String(assignment),
        scope,
      });
      void api<LiveMapRoute | null>(
        '/api/dsp/live-route-stops?' + query.toString(),
        undefined,
        signal,
        'low',
      )
        .then((route) => {
          if (!signal.aborted && route?.id === id && route.assignmentAt === assignment)
            setResult({ key, route });
        })
        .catch(() => {});
    }, 120);
    return () => {
      clearTimeout(timer);
      controller.abort();
    };
  }, [key, waiting, id, assignment, scope, active]);
  return waiting && !active.aborted && result?.key === key ? result.route : undefined;
}

export function useRoute(
  id: string | undefined,
  assignment: number | undefined,
  updatedAt: number | null,
  opening: number,
  active: AbortSignal,
  mapScope?: string,
) {
  const path = id ? routePath(id, assignment) : '';
  const early = useMemo(() => earlyRead(active), [active, updatedAt]);
  useEffect(() => early.cancel, [early]);
  const scope = path + '@' + opening;
  const reader = useMemo(() => detailReader(path, id), [path, id, opening]);
  const load = useCallback(
    async (signal: AbortSignal) => {
      const request = AbortSignal.any([active, signal]);
      request.throwIfAborted();
      const detail = await reader(request, early);
      request.throwIfAborted();
      return detail;
    },
    [active, reader, early],
  );
  const result = useData<LiveRouteDetail>(path, -1, String(updatedAt), scope, false, load);
  const preview = useOpening(id, assignment, mapScope, opening, active, result.loading);
  return { ...result, prepare: early.prepare, preview };
}
export function fetchStopDetails(
  routeId: string,
  stopId: string,
  assignment: number,
  signal: AbortSignal,
  receive: (parcels: LiveStopDetails['parcels']) => void,
) {
  const path = fleet + '/' + encodeURIComponent(routeId) + '/stops/' + encodeURIComponent(stopId);
  loadStop(signal, receive, async () => {
    try {
      return await api<LiveStopDetails>(path + '?assignment=' + assignment, undefined, signal);
    } catch (error) {
      if (error instanceof ApiError && error.code === 'live_routes_unavailable') {
        return { stopId, parcels: [], retryAfterMs: 15_000 };
      }
      throw error;
    }
  });
}

const additions = fleet + '/map-data/';

// Retry short bursts of read contention with jitter. A pan, view change or
// dismissed card aborts the wait and cannot start a request in the next view.
async function mapRead<T>(signal: AbortSignal, read: () => Promise<T>) {
  for (let attempt = 0; ; attempt++) {
    signal.throwIfAborted();
    try {
      return await read();
    } catch (error) {
      if (!(error instanceof ApiError) || error.status !== 503 || attempt >= 2) throw error;
      signal.throwIfAborted();
      await new Promise<void>((resolve) => {
        const done = () => {
          clearTimeout(timer);
          signal.removeEventListener('abort', done);
          resolve();
        };
        const timer = setTimeout(done, (25 + Math.random() * 50) * (attempt + 1));
        signal.addEventListener('abort', done, { once: true });
      });
    }
  }
}

async function unzip(file: Blob) {
  if (!file.size) return new ArrayBuffer(0);
  return new Response(file.stream().pipeThrough(new DecompressionStream('gzip'))).arrayBuffer();
}

export function currentOverlay(signal: AbortSignal, block: string) {
  return mapRead(signal, () =>
    api<MapOverlay | null>(additions + 'current?window=' + block, undefined, signal),
  );
}

export async function overlayTile(version: string, x: number, y: number, signal: AbortSignal) {
  return unzip(
    await mapRead(signal, () => picture(additions + version + '/14/' + x + '/' + y, signal)),
  );
}

export async function fetchAddressTile(
  base: string,
  x: number,
  y: number,
  signal: AbortSignal,
  version?: string,
) {
  const suffix = '/' + x + '/' + y;
  if (version) {
    try {
      const file = await mapRead(signal, () =>
        picture(additions + version + '/15' + suffix, signal),
      );
      // The length counts compressed bytes in the first member. DecompressionStream
      // takes a single gzip stream, so feed it each member separately.
      const split = 4 + new DataView(await file.slice(0, 4).arrayBuffer()).getUint32(0);
      if (split > file.size) throw new Error('Truncated address tile');
      const [data, extra] = await Promise.all([
        unzip(file.slice(4, split)),
        unzip(file.slice(split)),
      ]);
      return { x, y, data, extra };
    } catch (error) {
      signal.throwIfAborted();
      // An installed generation may change between the catalog read and this selection.
      if (!(error instanceof ApiError) || error.status !== 404) throw error;
    }
  }
  const tile = await mapRead(signal, () => picture(fleet + '/addresses/' + base + suffix, signal));
  return { x, y, data: await unzip(tile), extra: undefined };
}

export const surveyPath = '/api/platform/map-data';
export async function previewStreet(z: string, x: string, y: string, signal: AbortSignal) {
  const url = surveyPath + '?street=' + z + '&x=' + x + '&y=' + y;
  return unzip(await picture(url, signal));
}
export function useSurvey() {
  return useData<Survey>(surveyPath, -1);
}
export function useFirstArea(state: string) {
  const query = new URLSearchParams({ state, limit: '1' });
  return useData<Areas>(state ? surveyPath + '?' + query.toString() : '', -1);
}
export function useClusters(day: string) {
  const path = day ? surveyPath + '?day=' + day : '';
  const load = useCallback(
    async (signal: AbortSignal): Promise<Areas> => {
      const bytes = await unzip(await picture(path, signal));
      signal.throwIfAborted();
      const rows = JSON.parse(new TextDecoder().decode(bytes)) as [
        string,
        number,
        number,
        number,
        number,
      ][];
      return {
        areas: rows.map(([state, id, n, c, h]) => ({
          state,
          name: state,
          id,
          series: [[day, n, c, h]],
        })),
        more: false,
      };
    },
    [path, day],
  );
  return useData<Areas>(path, -1, undefined, path, false, load);
}
export function usePlaces(query: string) {
  return useData<Place[]>(query ? surveyPath + '?' + query : '', -1);
}

export function useCells(query: string) {
  return useData<Cell[]>(query ? surveyPath + '?' + query : '', -1);
}

export function blockIds(path: string, signal: AbortSignal) {
  return mapRead(signal, () => api<[number][]>(path, undefined, signal));
}

export async function fetchBlock(id: number, signal: AbortSignal) {
  const file = await mapRead(signal, () => picture(surveyPath + '?tile=' + id, signal));
  const bytes = await unzip(file);
  signal.throwIfAborted();
  return {
    block: JSON.parse(new TextDecoder().decode(bytes)) as Block,
    bytes: bytes.byteLength,
  };
}

export function useLookups() {
  return useData<Lookups>(surveyPath + '/lookups', -1);
}
// Best effort only. Drop a pending batch when leaving the map. Never delay a
// result, retry, or send a report with the next session's credentials.
export function lookupBatch() {
  const controller = new AbortController();
  const samples: { result: string; bucket: number }[] = [];
  let timer: number | undefined;
  return {
    add(result: 'copy' | 'direct' | 'nearby' | 'missing' | 'failed', ms: number) {
      if (controller.signal.aborted || samples.length >= 64) return;
      samples.push({ result, bucket: buckets.findIndex((limit) => ms <= limit) });
      timer ??= window.setTimeout(() => {
        timer = undefined;
        const body = {
          mobile: window.matchMedia('(pointer: coarse)').matches,
          samples: samples.splice(0),
        };
        void api(
          '/api/dsp/live-routes/lookups',
          body,
          AbortSignal.any([controller.signal, AbortSignal.timeout(4000)]),
        ).catch(() => {});
      }, 10000);
    },
    cancel() {
      controller.abort();
      window.clearTimeout(timer);
    },
  };
}
