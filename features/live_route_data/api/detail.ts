import type { LiveOverview, LiveRouteDetail, LiveRoutePatch } from './index.js';

// A changed route replaces all its stops, including an empty list when its
// last issue clears. The server scopes cursors to continuous assignments and one map tab.
export function applyOverview(
  previous: LiveOverview | undefined,
  answer: LiveOverview,
): LiveOverview | undefined {
  if (!answer.base) {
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
  if (!answer.routes.length && answer.loaded === previous.loaded) {
    return { ...answer, routes: previous.routes };
  }
  const routes = new Map(previous.routes.map((r) => [r.id, r]));
  for (const next of answer.routes) {
    const old = routes.get(next.id);
    if (old && old.assignmentAt !== next.assignmentAt) return;
    routes.set(next.id, next);
  }
  if (routes.size !== answer.loaded) return;
  return { ...answer, routes: [...routes.values()] };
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
