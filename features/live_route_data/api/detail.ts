import type { LiveRouteDetail, LiveRoutePatch } from './index.js';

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
