import type { LiveDriver, LivePoint, LiveStop } from '../api/index.js';

export const paces = {
  late: 'Really behind',
  behind: 'Slightly behind',
  ahead: 'Ahead',
  done: 'Finished',
  unknown: 'No pace',
};
export type Pace = keyof typeof paces;
export const states = { left: 'Left', completed: 'Done', issue: 'Issues' };
export type StopState = keyof typeof states;
export const stopTabs = { all: 'All', ...states };
export type StopTab = keyof typeof stopTabs;

/** A count from the current plan takes precedence over a broad risk flag. */
export function pace(d: LiveDriver): Pace {
  if ((d.total > 0 && d.completed >= d.total) || d.pace === 'COMPLETE') return 'done';
  if (d.delta != null) return d.delta <= -10 ? 'late' : d.delta < 0 ? 'behind' : 'ahead';
  if (d.pace === 'AT_RISK') return 'late';
  if (d.pace === 'BEHIND') return 'behind';
  if (d.pace === 'ON_TIME' || d.pace === 'AHEAD') return 'ahead';
  return 'unknown';
}

export function paceLabel(d: LiveDriver) {
  const group = pace(d);
  if (group === 'done' || group === 'unknown') return paces[group];
  if (d.delta === 0 || (d.delta == null && d.pace === 'ON_TIME')) return 'On time';
  if (d.delta == null) return paces[group];
  return Math.abs(d.delta) + (d.delta < 0 ? ' behind' : ' ahead');
}
export function initials(name: string) {
  const words = name.trim().split(/\s+/);
  return (
    [words[0], words.length > 1 ? words.at(-1) : '']
      .map((w) => Array.from(w ?? '')[0])
      .join('')
      .toUpperCase() || '?'
  );
}
export function stopState(s: LiveStop): StopState {
  if (s.packages.some((p) => p.status === 'issue')) return 'issue';
  return s.packages.some((p) => p.status === 'left') ? 'left' : 'completed';
}
export function nextStop(stops: LiveStop[]): LiveStop | undefined {
  let best: LiveStop | undefined;
  for (const s of stops) {
    if (stopState(s) === 'left' && (!best || s.number < best.number)) best = s;
  }
  return best;
}
export function valid(point: LivePoint | null): point is LivePoint {
  return (
    !!point &&
    Number.isFinite(point.latitude) &&
    Number.isFinite(point.longitude) &&
    Math.abs(point.latitude) <= 85.05112878 &&
    Math.abs(point.longitude) <= 180 &&
    (point.latitude !== 0 || point.longitude !== 0)
  );
}
export function matchesDriver(d: LiveDriver, query: string) {
  return [d.name, d.route, d.phone, d.van].some((value) => value?.toLowerCase().includes(query));
}
export function matchesStop(s: LiveStop, query: string) {
  return (
    String(s.number).startsWith(query.replace(/^#/, '')) ||
    !!s.address?.toLowerCase().includes(query) ||
    s.packages.some((p) => p.tracking?.toLowerCase().includes(query))
  );
}
export function visibleStops(stops: LiveStop[], tab: StopTab, query: string) {
  if (query) return stops.filter((s) => matchesStop(s, query));
  if (tab === 'all') return [...stops].sort((a, b) => a.number - b.number);
  const rows = stops.filter((s) => stopState(s) === tab);
  return tab === 'left' ? rows : rows.reverse();
}
export function clockIn(timezone: string) {
  const fmt = new Intl.DateTimeFormat('en-US', {
    hour: 'numeric',
    minute: '2-digit',
    timeZone: timezone,
  });
  return (stamp: number | null) => (stamp == null ? '—' : fmt.format(stamp));
}
export type Clock = ReturnType<typeof clockIn>;
