import type { LiveDriver, LiveParcel, LivePoint, LiveRoutePace, LiveStop } from '../api/index.js';

export const paces = {
  behind: 'Behind',
  risk: 'At risk',
  onTime: 'On time',
  ahead: 'Ahead',
  done: 'Complete',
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

/** Cortex assesses risk independently of the stop gap and each helper's remaining work. */
export function pace(d: LiveRoutePace): Pace {
  if (d.pace === 'COMPLETE') return 'done';
  if (d.pace === 'AT_RISK') return 'risk';
  if (d.pace === 'BEHIND') return 'behind';
  if (d.pace === 'ON_TIME') return 'onTime';
  if (d.pace === 'AHEAD') return 'ahead';
  return 'unknown';
}

export function paceLabel(d: LiveRoutePace) {
  const group = pace(d);
  if (group === 'done' || group === 'unknown' || group === 'onTime' || !d.delta)
    return paces[group];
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

export function parcelState(p: LiveParcel): StopState {
  if (p.status === 'issue') return 'issue';
  // A loadout scan on a delivery isn't a completed pickup.
  return p.status === 'delivered' || (p.task === 'PICK_UP' && p.status === 'picked_up')
    ? 'completed'
    : 'left';
}

export function stopState(s: LiveStop): StopState {
  if (s.packages.some((p) => p.status === 'issue')) return 'issue';
  return s.packages.length && s.packages.every((p) => parcelState(p) === 'completed')
    ? 'completed'
    : 'left';
}
// Common reasons first, so live counts don't reshuffle the map buttons.
export const issueNames = new Map([
  ['BC', 'Business closed'],
  ['UTA', 'Unable to access'],
  ['Missing', 'Missing'],
  ['CU', 'Customer unavailable'],
  ['NSL', 'No secure location'],
  ['UTL', 'Unable to locate'],
  ['DOG', 'Dog on property'],
  ['LF', 'Locker full'],
  ['LI', 'Locker issue'],
  ['OTP', 'One-time password unavailable'],
  ['CAN', 'Cancelled'],
  ['DAM', 'Damaged'],
  ['BW', 'Bad weather'],
  ['CR', 'Customer refused'],
  ['OODT', 'Out of delivery time'],
]);
const ISSUE_ACRONYMS: Record<string, string> = {
  ACCESS_PROBLEM: 'UTA',
  UNABLE_TO_ACCESS: 'UTA',
  NO_ACCESS: 'UTA',
  INACCESSIBLE_DELIVERY_LOCATION: 'UTA',
  INACCESSIBLE_PICKUP_LOCATION: 'UTA',
  MISSING_OR_INCORRECT_ACCESS_CODE: 'UTA',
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
  OBJECT_MISSING: 'Missing',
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
  NO_LOCKER_AVAILABLE: 'LF',
  LOCKER_ISSUE: 'LI',
  OTP_UNAVAILABLE: 'OTP',
  OTP_NOT_AVAILABLE: 'OTP',
  OTP: 'OTP',
  CANCELLED: 'CAN',
  CANCELED: 'CAN',
  TR_CANCELLED: 'CAN',
  ORDER_CANCELLED: 'CAN',
  ORDER_CANCELED: 'CAN',
  CANCELLED_BY_CUSTOMER: 'CAN',
  NO_LONGER_NEEDED: 'CAN',
  PICKUP_FAILED: 'Pickup Failed',
};
const DELIVERY_OUTCOMES: Record<string, string> = {
  DELIVERED_TO_DOORSTEP: 'Front door',
  DELIVERED_TO_PORCH: 'Front porch',
  DELIVERED_TO_FRONT_DOOR: 'Front door',
  DELIVERED_TO_REAR_DOOR: 'Rear door',
  DELIVERED_TO_SIDE_PORCH: 'Side porch',
  DELIVERED_TO_MAIL_ROOM: 'Mailroom',
  DELIVERED_TO_MAIL_ROOM_CLERK: 'Mailroom',
  DELIVERED_TO_RECEPTIONIST: 'Receptionist',
  DELIVERED_TO_GARAGE: 'Garage',
  DELIVERED_TO_LOCKER: 'Locker',
  DELIVERED_TO_EVERYWHERE_LOCKER: 'Locker',
  DELIVERED_TO_HOUSEHOLD_MEMBER: 'Household member',
  DELIVERED_TO_CUSTOMER: 'Customer',
  DELIVERED_TO_SAFE_LOCATION: 'Safe location',
  DELIVERED_TO_NEIGHBOR: 'Neighbor',
  DELIVERED_TO_SECURITY_GUARD: 'Security',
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
export function formatOutcome(parcel: Pick<LiveParcel, 'status' | 'reason'>): string {
  if (parcel.status === 'issue') {
    return parcel.reason ? formatReason(parcel.reason) : 'Issue';
  }
  if (parcel.status === 'delivered') {
    if (!parcel.reason) return 'Delivered';
    const key = parcel.reason
      .trim()
      .toUpperCase()
      .replace(/[^A-Z0-9]+/g, '_');
    if (DELIVERY_OUTCOMES[key]) return DELIVERY_OUTCOMES[key];
    return formatReason(key.replace(/^DELIVERED_TO_/, ''));
  }
  if (parcel.status === 'picked_up') return 'Picked up';
  return 'On van';
}
const TOTE_DOTS: [RegExp, string, string, string][] = [
  [/^(?:YEL|YLO|YELLOW)\b/i, '#eab308', 'YEL', 'Yellow'],
  [/^(?:GRE|GRN|GREEN)\b/i, '#10b981', 'GRE', 'Green'],
  [/^(?:ORA|ORG|ORANGE)\b/i, '#f97316', 'ORA', 'Orange'],
  [/^(?:NAV|NVY|NAVY)\b/i, '#11618a', 'NAV', 'Navy'],
  [/^(?:BLU|BLUE)\b/i, '#3b82f6', 'BLU', 'Blue'],
  [/^(?:BLK|BLACK)\b/i, '#64748b', 'BLK', 'Black'],
  [/^(?:RED)\b/i, '#ef4444', 'RED', 'Red'],
  [/^(?:PUR|PURPLE)\b/i, '#a855f7', 'PUR', 'Purple'],
  [/^(?:PNK|PINK)\b/i, '#ec4899', 'PNK', 'Pink'],
  [/^(?:GRY|GRAY|GREY)\b/i, '#94a3b8', 'GRY', 'Gray'],
];
export type ToteBadge = { color: string; label: string; name: string };
export function parseTote(raw: string | null | undefined): ToteBadge | null {
  const trimmed = raw?.trim();
  if (!trimmed || trimmed.toUpperCase() === 'N/A') return null;
  // Scanned bag codes put the color after the number, e.g. NA_HA-DB-3318_GRN.
  const code = /(?:^|[-_])(\d+)[-_]([a-z]{3})$/i.exec(trimmed);
  for (const [pattern, color, abbr, name] of TOTE_DOTS) {
    if (code && pattern.test(code[2]!)) {
      return { color, label: code[2]!.toUpperCase() + ' ' + code[1], name: name + ' ' + code[1] };
    }
    if (pattern.test(trimmed)) {
      const num = trimmed
        .replace(pattern, '')
        .replace(/^[\s\-_#]+/, '')
        .trim();
      return { color, label: num ? abbr + ' ' + num : abbr, name: num ? name + ' ' + num : name };
    }
  }
  return { color: '#94a3b8', label: trimmed, name: trimmed };
}

export function matchesPackage(p: LiveParcel, query: string) {
  if (
    p.tracking?.toLowerCase().includes(query) ||
    p.driverAid?.toLowerCase().includes(query) ||
    p.tote?.toLowerCase().includes(query)
  )
    return true;
  const tote = parseTote(p.tote);
  return (
    !!tote && (tote.label.toLowerCase().includes(query) || tote.name.toLowerCase().includes(query))
  );
}

export type StopLocationGroup = {
  key: string;
  index: number;
  address: string;
  planned: LivePoint | null;
  notes: string[];
  accessCodes: string[];
  packages: LiveParcel[];
  scans: DeliveryScan[];
  maxFeet: number | null;
  far: boolean;
};
export function stopLocations(stop: LiveStop): {
  groups: StopLocationGroup[];
  multiLocation: boolean;
  animal: boolean;
  allScans: DeliveryScan[];
} {
  const byKey = new Map<string, StopLocationGroup>();
  const fallbackAddr = stop.address || `Stop ${stop.number}`;
  const fallbackPoint = valid(stop.position) ? stop.position : null;
  let animal = false;
  for (const parcel of stop.packages) {
    if (parcel.animal) animal = true;
    const addr = (parcel.address?.trim() || fallbackAddr).trim();
    const key = parcel.addressId?.trim() ? `id:${parcel.addressId.trim()}` : addr.toLowerCase();
    let group = byKey.get(key);
    if (!group) {
      group = {
        key,
        index: byKey.size + 1,
        address: addr,
        planned: valid(parcel.plannedPosition) ? parcel.plannedPosition : null,
        notes: [],
        accessCodes: [],
        packages: [],
        scans: [],
        maxFeet: null,
        far: false,
      };
      byKey.set(key, group);
    } else if (!group.planned && valid(parcel.plannedPosition)) {
      group.planned = parcel.plannedPosition;
    }
    group.packages.push(parcel);
    for (const note of parcel.notes) {
      if (note && !group.notes.includes(note)) group.notes.push(note);
    }
    for (const code of parcel.accessCodes) {
      if (code && !group.accessCodes.includes(code)) group.accessCodes.push(code);
    }
  }
  const groups = Array.from(byKey.values());
  const allScans: DeliveryScan[] = [];
  for (const group of groups) {
    if (!group.planned) group.planned = fallbackPoint;
    group.scans = clusterScans(group.packages, group.planned, group.key, group.index);
    for (const scan of group.scans) {
      allScans.push(scan);
      if (scan.feet != null && (group.maxFeet == null || scan.feet > group.maxFeet)) {
        group.maxFeet = scan.feet;
      }
      if (scan.far) group.far = true;
    }
  }
  return { groups, multiLocation: groups.length > 1, animal, allScans };
}
export function issueCode(raw: string): string {
  const key = raw
    .trim()
    .toUpperCase()
    .replace(/[^A-Z0-9]+/g, '_')
    .replace(/^_|_$/g, '');
  return ISSUE_ACRONYMS[key] ?? (issueNames.has(key) ? key : formatReason(raw));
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
  behind: 0,
  risk: 1,
  onTime: 2,
  ahead: 3,
  done: 4,
  unknown: 5,
};

// Count a shared route once, but keep a single marker per driver. A rescue
// can match a route search or risk filter even when the primary route doesn't.
export function paceGroups(drivers: LiveDriver[], query: string, selected?: Pace) {
  const visible: LiveDriver[] = [];
  const counts = new Map<Pace, number>();
  const counted = new Set<string>();
  for (const driver of drivers) {
    let match: LiveDriver | undefined;
    for (const plan of [driver, ...driver.assists]) {
      const row = plan === driver ? driver : { ...driver, ...plan };
      if (query && !matchesDriver(row, query)) continue;
      const group = pace(plan);
      if (!match && (!selected || group === selected)) match = row;
      // A confirmed route can have unknown risk. Only unverified assignments have null pace.
      if (plan.pace != null && plan.route) {
        if (counted.has(plan.route)) continue;
        counted.add(plan.route);
      }
      counts.set(group, (counts.get(group) ?? 0) + 1);
    }
    if (match) visible.push(match);
  }
  return { visible, counts };
}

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
    s.packages.some((p) => p.address?.toLowerCase().includes(query) || matchesPackage(p, query))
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
export const FAR_SCAN_FEET = 100;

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
  planned: LivePoint | null;
  feet: number | null;
  far: boolean;
  issue: boolean;
  locKey: string;
  locIndex: number;
};

function clusterScans(
  packages: LiveParcel[],
  planned: LivePoint | null,
  locKey: string,
  locIndex: number,
): DeliveryScan[] {
  const clusters: { lat: number; lng: number; count: number; allIssue: boolean }[] = [];
  for (const parcel of packages) {
    if (
      parcel.task === 'PICK_UP' ||
      parcel.status === 'picked_up' ||
      parcel.status === 'left' ||
      !valid(parcel.position)
    )
      continue;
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
      planned,
      feet,
      far: (feet != null && feet >= FAR_SCAN_FEET) || c.allIssue,
      issue: c.allIssue,
      locKey,
      locIndex,
    };
  });
}

/** Distinct actual scan points on a stop, clustering packages scanned at the same spot per location. */
export function deliveryScans(stop: LiveStop): DeliveryScan[] {
  return stopLocations(stop).allScans;
}
