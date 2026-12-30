import type { LiveOverview, LiveRouteDetail, LiveRoutePatch, LiveStopDetails } from './index.js';

// A changed route replaces all its stops, including an empty list when its
// last issue clears. The server scopes cursors to continuous assignments and one map tab.
export function applyOverview(
  previous: LiveOverview | undefined,
  answer: LiveOverview,
): LiveOverview | undefined {
  if (!answer.base) {
    if (answer.edits) return;
    if (answer.routes || !previous || previous.cursor !== answer.cursor) return answer;
    return previous.updatedAt === answer.updatedAt && previous.refreshing === answer.refreshing
      ? previous
      : { ...answer, routes: previous.routes };
  }
  if (
    !previous?.routes ||
    !answer.routes ||
    previous.cursor !== answer.base ||
    previous.updatedAt > answer.updatedAt
  )
    return;
  if (!answer.routes.length && !answer.edits?.length && answer.loaded === previous.loaded) {
    return { ...answer, routes: previous.routes };
  }
  const routes = new Map(previous.routes.map((r) => [r.id, r]));
  const touched = new Set<string>();
  for (const next of answer.routes) {
    if (touched.has(next.id)) return;
    touched.add(next.id);
    const old = routes.get(next.id);
    if (old && old.assignmentAt !== next.assignmentAt) return;
    routes.set(next.id, next);
  }
  // Never mutate the base. Reject the entire update on stale membership, order or identity.
  for (const [id, assignment, changes] of answer.edits ?? []) {
    const route = routes.get(id);
    if (!route || route.assignmentAt !== assignment || touched.has(id)) return;
    touched.add(id);
    const stops = route.stops.slice();
    let last = -1;
    for (const [index, key, state] of changes) {
      const stop = stops[index];
      if (
        !Number.isInteger(index) ||
        index <= last ||
        !stop ||
        stop.id !== key ||
        !['left', 'completed', 'issue'].includes(state)
      )
        return;
      stops[index] = { ...stop, state };
      last = index;
    }
    routes.set(id, { ...route, stops });
  }
  if (routes.size !== answer.loaded) return;
  return { ...answer, edits: undefined, routes: [...routes.values()] };
}

// Indices are meaningful only within one immutable answer. Leave that answer
// intact until every change has been checked.
export function applyDetail(
  previous: LiveRouteDetail,
  patch: LiveRoutePatch,
): LiveRouteDetail | undefined {
  if (
    !patch ||
    patch.id !== previous.id ||
    !patch.base ||
    patch.base !== previous.cursor ||
    !patch.cursor ||
    patch.count !== previous.stops.length ||
    !Array.isArray(patch.changes) ||
    !Array.isArray(patch.estimates)
  )
    return;
  const stops = previous.stops.slice();
  const seen = new Set<number>();
  const accept = (i: number) => {
    if (!Number.isInteger(i) || !stops[i] || seen.has(i)) return false;
    seen.add(i);
    return true;
  };
  for (const entry of patch.changes) {
    if (!Array.isArray(entry) || entry.length !== 2) return;
    const [i, stop] = entry;
    if (
      !accept(i) ||
      stop?.id !== stops[i]!.id ||
      stop.number !== stops[i]!.number ||
      !Array.isArray(stop.packages)
    )
      return;
    stops[i] = stop;
  }
  for (const entry of patch.estimates) {
    if (!Array.isArray(entry) || entry.length !== 2) return;
    const [i, expectedAt] = entry;
    if (!accept(i) || (expectedAt !== null && !Number.isFinite(expectedAt))) return;
    stops[i] = { ...stops[i]!, expectedAt };
  }
  return {
    id: previous.id,
    cursor: patch.cursor,
    updatedAt: patch.updatedAt,
    stops: seen.size ? stops : previous.stops,
  };
}

// Paint useful rows immediately. Only the open stop gets one quiet retry.
// The server rechecks membership and asks Cortex only for missing tasks.
export function loadStop(
  signal: AbortSignal,
  receive: (parcels: LiveStopDetails['parcels']) => void,
  read: () => Promise<LiveStopDetails>,
) {
  async function attempt(first: boolean) {
    if (signal.aborted) return;
    const answer = await read().catch(() => undefined);
    if (signal.aborted) return;
    receive(answer?.parcels ?? []);
    if (!first || answer?.retryAfterMs == null) return;
    const timer = setTimeout(() => {
      signal.removeEventListener('abort', cancel);
      void attempt(false);
    }, answer.retryAfterMs + 100);
    const cancel = () => clearTimeout(timer);
    signal.addEventListener('abort', cancel, { once: true });
  }
  void attempt(true);
}
