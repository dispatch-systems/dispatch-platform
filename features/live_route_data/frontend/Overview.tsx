import { useMemo, type ReactNode } from 'react';
import { ArrowRight, MapPin, TriangleAlert, Users, X } from 'lucide-react';
import { SearchInput } from '../../../core/shell/frontend/ui/index.js';
import { useOverview, type FleetMode, type FleetView } from '../api/client.js';
import type {
  LiveDriver,
  LiveIssueKind,
  LiveMapStop,
  LiveOverview,
  LivePackageIssue,
} from '../api/index.js';
import type { demo } from './demo.js';
import type { HoverStore } from './hover.js';
import { formatReason, issueCode, issueNames, matchesDriver, states, stopState } from './model.js';

export type FleetPoint = LiveMapStop & { driver: LiveDriver; key: string };
const modes = ['drivers', 'all', 'issues'] as const;
export const modeNames = { drivers: 'Drivers', all: 'All stops', issues: 'Issues' };
const icons = { drivers: Users, all: MapPin, issues: TriangleAlert };
const categories = {
  all: 'All',
  missing: 'Missing',
  reattemptable: 'Reattemptable',
  undeliverable: 'Undeliverable',
  returned: 'Returned',
  pickupFailed: 'Pickup failed',
  other: 'Other',
} satisfies Record<'all' | LiveIssueKind, string>;
export type IssueFilter = keyof typeof categories;
const filters = Object.keys(categories) as IssueFilter[];

function issueLabel(p: LivePackageIssue) {
  const label = categories[p.kind];
  if (!p.reason || p.reason === 'OBJECT_MISSING') return label;
  const reason = formatReason(p.reason);
  return p.kind === 'other' || reason === label ? reason : label + ' · ' + reason;
}

function example(sample: ReturnType<typeof demo>, details: boolean): LiveOverview {
  const { drivers, updatedAt } = sample;
  let completed = 0,
    left = 0,
    issues = 0;
  const routes = details
    ? drivers.map((d) => ({
        id: d.id,
        assignmentAt: d.assignmentAt,
        stops: sample.route(d).stops.map((s) => {
          const state = stopState(s);
          if (state === 'left') left++;
          else if (state === 'issue') issues++;
          else completed++;
          return {
            id: s.id,
            number: s.number,
            position: s.position,
            address: s.address,
            state,
            reason: s.packages.find((p) => p.status === 'issue')?.reason ?? null,
            exceptions:
              state === 'issue'
                ? s.packages.flatMap((p) =>
                    p.exception
                      ? [{ kind: p.exception, reason: p.reason, tracking: p.tracking }]
                      : [],
                  )
                : undefined,
          };
        }),
      }))
    : null;
  if (!details)
    for (const d of drivers) {
      left += d.total - d.completed;
      completed += d.completed - d.issues;
      issues += d.issues;
    }
  const packageIssues = drivers.reduce((sum, d) => sum + d.issues, 0);
  return {
    cursor: 'demo',
    updatedAt,
    loaded: drivers.length,
    left,
    completed,
    issues,
    packageIssues,
    refreshing: false,
    routes,
  };
}

export function useFleetMap(
  data: FleetView,
  sample: ReturnType<typeof demo> | null,
  mode: FleetMode,
  open: boolean,
  query: string,
  filter: IssueFilter,
  reasons: string[],
) {
  const details = mode !== 'drivers' && !open;
  const local = useMemo(() => (sample ? example(sample, details) : undefined), [sample, details]);
  const result = useOverview(data, mode, !open);
  const index = local ?? result.data;
  const routes = index?.routes;
  const drivers = sample?.drivers ?? data.assignments;
  const { points, counts, reasonCounts } = useMemo(() => {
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
    if (!details || !routes) return { points: [], counts, reasonCounts };
    const byId = new Map(drivers.map((d) => [d.id, d]));
    const pins: FleetPoint[] = [];
    for (const route of routes) {
      const driver = byId.get(route.id);
      if (!driver || driver.assignmentAt !== route.assignmentAt) continue;
      const matched = !query || matchesDriver(driver, query);
      for (const stop of route.stops) {
        let exceptions: LivePackageIssue[] | undefined;
        if (mode === 'issues') {
          if (stop.state !== 'issue') continue;
          const whole =
            matched ||
            stop.address?.toLowerCase().includes(query) ||
            String(stop.number).startsWith(query.replace(/^#/, ''));
          exceptions = stop.exceptions?.filter((p) => {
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
        } else if (!matched) continue;
        pins.push({
          ...stop,
          exceptions,
          driver,
          key: JSON.stringify([driver.id, driver.assignmentAt, stop.id]),
        });
      }
    }
    return { points: pins, counts, reasonCounts };
  }, [routes, drivers, mode, query, details, filter, reasons]);
  return { index, points, counts, reasonCounts, error: result.error };
}

export function OverviewControls({
  mode,
  count,
  matchingPackages,
  matchingStops,
  reasonFilters,
  index,
  error,
  change,
}: {
  mode: FleetMode;
  count: number;
  matchingPackages: number;
  matchingStops: number;
  reasonFilters: ReactNode;
  index?: LiveOverview;
  error: string;
  change: (mode: FleetMode) => void;
}) {
  const total = index ? index.completed + index.left + index.issues : undefined;
  const counts = { drivers: count, all: total, issues: index?.packageIssues };
  const all = index && index.loaded === count;
  let coverage;
  if (!count) coverage = 'No live routes';
  else if (error) coverage = 'Route data unavailable';
  else if (!index) coverage = 'Loading…';
  else if (!all) coverage = index.loaded + ' of ' + count + ' routes';
  else if (mode === 'issues' && !index.issues) coverage = 'No issues';
  else if (!total) coverage = 'No stops';
  return (
    <>
      {mode !== 'drivers' && (
        <div className="lr-legend lr-stop-legend" key={mode}>
          {index && mode === 'all' && (
            <>
              <span data-state="left">
                Left <b>{index.left}</b>
              </span>
              <span data-state="completed">
                Done <b>{index.completed}</b>
              </span>
            </>
          )}
          {index && mode === 'issues' && (
            <span>
              Packages <b>{matchingPackages}</b>
            </span>
          )}
          {index && (
            <span data-state="issue">
              Issue stops <b>{mode === 'issues' ? matchingStops : index.issues}</b>
            </span>
          )}
          {coverage && <small role="status">{coverage}</small>}
          {mode === 'issues' && reasonFilters}
        </div>
      )}
      <div className="lr-views" role="group" aria-label="Map view" data-view={mode}>
        {modes.map((key) => {
          const Icon = icons[key];
          return (
            <button key={key} type="button" aria-pressed={mode === key} onClick={() => change(key)}>
              <Icon size={15} />
              {modeNames[key]}
              <b>
                {key !== 'drivers' && count && !index?.loaded ? '–' : (counts[key] ?? 0)}
                {key !== 'drivers' && !!index?.loaded && !all && '+'}
              </b>
            </button>
          );
        })}
      </div>
    </>
  );
}

export function FleetIssues({
  points,
  counts,
  filter,
  reasons,
  change,
  query,
  search,
  select,
  hover,
  selected,
}: {
  points: FleetPoint[];
  counts: Record<IssueFilter, number>;
  filter: IssueFilter;
  reasons: string[];
  change: (filter: IssueFilter) => void;
  query: string;
  search: (value: string) => void;
  select: (s: FleetPoint) => void;
  hover: HoverStore;
  selected?: FleetPoint;
}) {
  return (
    <>
      <div className="lr-search">
        <SearchInput
          type="search"
          label="Search issues"
          placeholder="Search issues"
          value={query}
          onChange={search}
        />
      </div>
      <div className="lr-tabs lr-issue-filters" role="group" aria-label="Package status">
        {filters
          .filter((kind) => kind !== 'other' || counts.other > 0 || filter === 'other')
          .map((kind) => (
            <button
              key={kind}
              type="button"
              aria-pressed={kind === filter}
              onClick={() => change(kind)}
            >
              {categories[kind]} <b>{counts[kind]}</b>
            </button>
          ))}
      </div>
      <div className="lr-scroll" key={JSON.stringify([filter, reasons, query])}>
        {points.map((p) => (
          <button
            className="lr-stop-row"
            key={p.key}
            aria-pressed={selected === p}
            onClick={() => select(p)}
            onPointerEnter={() => hover.set(p.key)}
            onPointerLeave={() => hover.clear(p.key)}
          >
            <span className="lr-face" data-state="issue">
              {p.number}
            </span>
            <span className="lr-grow">
              <b>{p.address || 'Stop ' + p.number}</b>
              <small>{[p.driver.route, p.driver.name].filter(Boolean).join(' · ')}</small>
              {p.exceptions?.map((item, i) => (
                <span key={i} className="lr-package-issue">
                  <span className="lr-issue-tag">{issueLabel(item)}</span>
                  {item.tracking && <span>{item.tracking}</span>}
                </span>
              ))}
            </span>
          </button>
        ))}
        {(!!query || filter !== 'all' || reasons.length > 0) && !points.length && (
          <div className="lr-empty">No matches</div>
        )}
      </div>
    </>
  );
}

export function FleetCard({
  point,
  close,
  open,
}: {
  point: FleetPoint;
  close: () => void;
  open: () => void;
}) {
  return (
    <div className="lr-fleet-card" key={point.key}>
      <button type="button" aria-label="Close" onClick={close}>
        <X size={16} />
      </button>
      <small>
        {[point.driver.route, point.driver.name, 'Stop ' + point.number]
          .filter(Boolean)
          .join(' · ')}
      </small>
      <b>{point.address || 'Stop ' + point.number}</b>
      <span data-state={point.state}>
        {point.exceptions?.length
          ? [...new Set(point.exceptions.map(issueLabel))].join(' · ')
          : point.reason
            ? formatReason(point.reason)
            : states[point.state]}
      </span>
      <button type="button" onClick={open}>
        Open route <ArrowRight size={15} />
      </button>
    </div>
  );
}
