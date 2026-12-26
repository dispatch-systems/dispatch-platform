import type { LiveDriver, LivePoint, LiveStop } from '../api/index.js';

export const paces = {
  late: 'Really behind',
  behind: 'Slightly behind',
  ahead: 'Ahead',
  done: 'Finished',
  unknown: 'No pace',
};
export type Pace = keyof typeof paces;
export const driverSorts = {
  pace: 'Pace',
  route: 'CX',
  name: 'Name',
  finish: 'Finish',
  left: 'Stops left',
  issues: 'Issues',
} as const;
export type DriverSort = keyof typeof driverSorts;
export type SortDir = 'asc' | 'desc';
export const defaultSortDir: Record<DriverSort, SortDir> = {
  pace: 'asc',
  route: 'asc',
  name: 'asc',
  finish: 'asc',
  left: 'desc',
  issues: 'desc',
};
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
const ISSUE_ACRONYMS: Record<string, string> = {
  ACCESS_PROBLEM: 'UTA',
  UNABLE_TO_ACCESS: 'UTA',
  NO_ACCESS: 'UTA',
  ADDRESS_NOT_FOUND: 'UTL',
  UNABLE_TO_LOCATE: 'UTL',
  INCORRECT_ADDRESS: 'UTL',
  BAD_ADDRESS: 'UTL',
  NO_SECURE_LOCATION: 'NSL',
  BAD_WEATHER: 'BW',
  UNSAFE_DUE_TO_DOG: 'DOG',
  DOG_ON_PROPERTY: 'DOG',
  DOG: 'DOG',
  DAMAGED: 'DAM',
  PACKAGE_DAMAGED: 'DAM',
  MISSING: 'Missing',
  PACKAGE_MISSING: 'Missing',
  LOST: 'Missing',
  OUT_OF_DELIVERY_TIME: 'OODT',
  OUT_OF_DRIVE_TIME: 'OODT',
  PAST_DELIVERY_WINDOW: 'OODT',
  MISSED_DELIVERY_WINDOW: 'OODT',
  DELIVERY_TOO_LATE: 'OODT',
  TOO_LATE: 'OODT',
  BUSINESS_CLOSED: 'BC',
  CUSTOMER_UNAVAILABLE: 'CU',
  CUSTOMER_REFUSED: 'CR',
  REJECTED_BY_CUSTOMER: 'CR',
  REJECTED: 'CR',
  LOCKER_FULL: 'LF',
  LOCKER_ISSUE: 'LI',
  OTP_UNAVAILABLE: 'OTP',
  OTP: 'OTP',
  CANCELLED: 'CAN',
  CANCELED: 'CAN',
  ORDER_CANCELLED: 'CAN',
  ORDER_CANCELED: 'CAN',
  CANCELLED_BY_CUSTOMER: 'CAN',
  NO_LONGER_NEEDED: 'CAN',
  PICKUP_FAILED: 'Pickup Failed',
};
export function formatReason(raw: string): string {
  const trimmed = raw.trim();
  if (!trimmed) return '';
  if (!trimmed.includes('_') && trimmed !== trimmed.toUpperCase()) return trimmed;
  const words = trimmed
    .toLowerCase()
    .replace(/_+/g, ' ')
    .replace(/\botp\b/g, 'OTP');
  return words[0]!.toUpperCase() + words.slice(1);
}
export function issueCode(raw: string): string {
  const key = raw
    .trim()
    .toUpperCase()
    .replace(/[^A-Z0-9]+/g, '_')
    .replace(/^_|_$/g, '');
  return ISSUE_ACRONYMS[key] ?? formatReason(raw);
}
export type IssueTag = { code: string; full: string };
export function stopIssueTags(stop: LiveStop): IssueTag[] {
  const seen = new Set<string>();
  const tags: IssueTag[] = [];
  for (const parcel of stop.packages) {
    if (parcel.status !== 'issue' || !parcel.reason) continue;
    const code = issueCode(parcel.reason);
    if (!code || seen.has(code)) continue;
    seen.add(code);
    tags.push({ code, full: formatReason(parcel.reason) });
  }
  return tags;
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
const naturalCompare = new Intl.Collator(undefined, { numeric: true, sensitivity: 'base' });
const paceOrder: Record<Pace, number> = {
  late: 0,
  behind: 1,
  ahead: 2,
  done: 3,
  unknown: 4,
};
export function sortDrivers(drivers: LiveDriver[], by: DriverSort, dir: SortDir): LiveDriver[] {
  const sign = dir === 'asc' ? 1 : -1;
  return [...drivers].sort((a, b) => {
    let cmp = 0;
    if (by === 'pace') {
      const pa = pace(a);
      const pb = pace(b);
      if (pa === 'unknown' || pb === 'unknown') return pa === pb ? 0 : pa === 'unknown' ? 1 : -1;
      cmp = (paceOrder[pa] - paceOrder[pb] || (a.delta ?? 0) - (b.delta ?? 0)) * sign;
    } else if (by === 'route') {
      if (!a.route || !b.route) cmp = a.route === b.route ? 0 : a.route ? -1 : 1;
      else cmp = naturalCompare.compare(a.route, b.route) * sign;
    } else if (by === 'name') {
      cmp = naturalCompare.compare(a.name, b.name) * sign;
    } else if (by === 'finish') {
      if (a.finishAt == null || b.finishAt == null)
        cmp = a.finishAt === b.finishAt ? 0 : a.finishAt != null ? -1 : 1;
      else cmp = (a.finishAt - b.finishAt) * sign;
    } else if (by === 'left') {
      const leftA = Math.max(0, a.total - a.completed);
      const leftB = Math.max(0, b.total - b.completed);
      cmp = (leftA - leftB) * sign;
    } else if (by === 'issues') {
      cmp = (a.issues - b.issues) * sign;
    }
    return cmp || naturalCompare.compare(a.name, b.name);
  });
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

const EARTH_RADIUS_FEET = 20_902_231;
const SCAN_CLUSTER_FEET = 12;
const FAR_SCAN_FEET = 100;

export function distanceFeet(a: LivePoint, b: LivePoint): number {
  const rad = Math.PI / 180;
  const dLat = (b.latitude - a.latitude) * rad;
  const dLng = (b.longitude - a.longitude) * rad;
  const sinLat = Math.sin(dLat / 2);
  const sinLng = Math.sin(dLng / 2);
  const h =
    sinLat * sinLat + Math.cos(a.latitude * rad) * Math.cos(b.latitude * rad) * sinLng * sinLng;
  return 2 * EARTH_RADIUS_FEET * Math.asin(Math.min(1, Math.sqrt(h)));
}

export function formatDistance(feet: number): string {
  if (feet < 1000) return `${Math.round(feet)} ft`;
  const miles = feet / 5280;
  return `${miles >= 10 ? Math.round(miles) : miles.toFixed(1)} mi`;
}

export type DeliveryScan = {
  point: LivePoint;
  feet: number | null;
  far: boolean;
  issue: boolean;
};

/** Distinct actual scan points on a stop, clustering packages scanned at the same spot. */
export function deliveryScans(stop: LiveStop): DeliveryScan[] {
  const planned = valid(stop.position) ? stop.position : null;
  const clusters: { lat: number; lng: number; count: number; allIssue: boolean }[] = [];
  for (const parcel of stop.packages) {
    if (!valid(parcel.position)) continue;
    const { latitude, longitude } = parcel.position;
    const existing = clusters.find(
      (c) =>
        distanceFeet({ latitude: c.lat / c.count, longitude: c.lng / c.count }, parcel.position!) <=
        SCAN_CLUSTER_FEET,
    );
    if (existing) {
      existing.lat += latitude;
      existing.lng += longitude;
      existing.count += 1;
      existing.allIssue &&= parcel.status === 'issue';
    } else {
      clusters.push({
        lat: latitude,
        lng: longitude,
        count: 1,
        allIssue: parcel.status === 'issue',
      });
    }
  }
  return clusters.map((c) => {
    const point: LivePoint = { latitude: c.lat / c.count, longitude: c.lng / c.count };
    const feet = planned ? distanceFeet(planned, point) : null;
    return {
      point,
      feet,
      far: (feet != null && feet >= FAR_SCAN_FEET) || c.allIssue,
      issue: c.allIssue,
    };
  });
}
