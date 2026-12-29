import type {
  LiveDriver,
  LiveIssueKind,
  LiveMapRoute,
  LiveMapStop,
  LivePackageIssue,
} from '../api/index.js';
import type { FleetMode } from '../api/client.js';
import { formatReason, issueCode, issueNames, matchesDriver } from './model.js';

export type FleetPoint = LiveMapStop & {
  driver: Pick<LiveDriver, 'id' | 'name' | 'route' | 'assignmentAt'>;
  key: string;
};
export type FleetGroups = Map<string, FleetPoint[]>;
export const categories = {
  all: 'All',
  missing: 'Missing',
  reattemptable: 'Reattemptable',
  undeliverable: 'Undeliverable',
  returned: 'Returned',
  pickupFailed: 'Pickup failed',
  other: 'Other',
} satisfies Record<'all' | LiveIssueKind, string>;
export type IssueFilter = keyof typeof categories;
export const filters = Object.keys(categories) as IssueFilter[];

export function issueLabel(p: LivePackageIssue) {
  const label = categories[p.kind];
  if (!p.reason || p.reason === 'OBJECT_MISSING') return label;
  const reason = formatReason(p.reason);
  return p.kind === 'other' || reason === label ? reason : label + ' · ' + reason;
}

// A roster can change GPS, pace and counts without changing any of the stop
// markers. Retain only the identifying fields that appear on a stop card.
export function fleetProjector() {
  const cache = new WeakMap<LiveMapRoute, FleetPoint[]>();
  const pins = new WeakMap<LiveMapStop, FleetPoint>();
  function allStops(route: LiveMapRoute, { id, name, route: code }: LiveDriver) {
    const prior = cache.get(route);
    if (prior && prior[0]?.driver.name === name && prior[0].driver.route === code) return prior;
    const driver = { id, name, route: code, assignmentAt: route.assignmentAt };
    const points = route.stops.map((stop) => {
      const saved = pins.get(stop);
      if (
        saved &&
        saved.driver.id === id &&
        saved.driver.assignmentAt === route.assignmentAt &&
        saved.driver.name === name &&
        saved.driver.route === code
      )
        return saved;
      const point = {
        ...stop,
        exceptions: undefined,
        driver,
        key: JSON.stringify([id, route.assignmentAt, stop.id]),
      };
      pins.set(stop, point);
      return point;
    });
    cache.set(route, points);
    return points;
  }
  return (
    routes: LiveMapRoute[] | null | undefined,
    drivers: LiveDriver[],
    mode: FleetMode,
    query: string,
    filter: IssueFilter,
    reasons: string[],
  ) => {
    const counts: Record<IssueFilter, number> = {
      all: 0,
      missing: 0,
      reattemptable: 0,
      undeliverable: 0,
      returned: 0,
      pickupFailed: 0,
      other: 0,
    };
    // Keep a selected reason clearable even if the next refresh has no matches.
    const reasonCounts = new Map(reasons.map((code) => [code, 0]));
    const groups = new Map<string, FleetPoint[]>();
    const issues: FleetPoint[] = [];
    if (!routes) return { groups, issues, counts, reasonCounts };
    const byId = new Map(drivers.map((d) => [d.id, d]));

    for (const route of routes) {
      const driver = byId.get(route.id);
      if (!driver || driver.assignmentAt !== route.assignmentAt) continue;
      const matched = !query || matchesDriver(driver, query);
      if (mode === 'all') {
        if (matched) groups.set(driver.id, allStops(route, driver));
        continue;
      }
      const pins: FleetPoint[] = [];
      for (const stop of route.stops) {
        if (stop.state !== 'issue') continue;
        const whole =
          matched ||
          stop.address?.toLowerCase().includes(query) ||
          String(stop.number).startsWith(query.replace(/^#/, ''));
        const exceptions = stop.exceptions?.filter((p) => {
          const code = issueCode(p.reason ?? '') || categories[p.kind];
          if (
            !whole &&
            !p.tracking?.toLowerCase().includes(query) &&
            !code.toLowerCase().includes(query) &&
            !issueNames.get(code)?.toLowerCase().includes(query) &&
            !issueLabel(p).toLowerCase().includes(query) &&
            !p.reason?.toLowerCase().includes(query)
          )
            return false;
          // Each group counts matches for the other group so more choices stay available.
          const statusMatch = filter === 'all' || filter === p.kind;
          if (statusMatch) reasonCounts.set(code, (reasonCounts.get(code) ?? 0) + 1);
          if (reasons.length && !reasons.includes(code)) return false;
          counts.all++;
          counts[p.kind]++;
          return statusMatch;
        });
        if (!exceptions?.length) continue;

        pins.push({
          ...stop,
          exceptions,
          driver,
          key: JSON.stringify([driver.id, driver.assignmentAt, stop.id]),
        });
      }
      if (pins.length) {
        groups.set(driver.id, pins);
        issues.push(...pins);
      }
    }
    return { groups, issues, counts, reasonCounts };
  };
}

export function selectedPoint(groups: FleetGroups, key: string | undefined) {
  if (!key) return;
  for (const points of groups.values()) {
    const match = points.find((p) => p.key === key);
    if (match) return match;
  }
}
