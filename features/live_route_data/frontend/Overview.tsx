import { WindowRows } from './WindowRows.js';
import { useMemo, type ReactNode } from 'react';
import { ArrowRight, MapPin, TriangleAlert, Users, X } from 'lucide-react';
import { SearchInput } from '../../../core/shell/frontend/ui/index.js';
import { useOverview, type FleetMode, type FleetView } from '../api/client.js';
import type { LiveOverview } from '../api/index.js';
import type { demo } from './demo.js';
import type { HoverStore } from './hover.js';
import { formatReason, states, stopState } from './model.js';
import {
  categories,
  filters,
  issueLabel,
  fleetProjector,
  type FleetPoint,
  type IssueFilter,
} from './fleet-points.js';

const modes = ['drivers', 'all', 'issues'] as const;
export const modeNames = { drivers: 'Drivers', all: 'All stops', issues: 'Issues' };
const icons = { drivers: Users, all: MapPin, issues: TriangleAlert };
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
  const project = useMemo(() => fleetProjector(), []);
  const resultPoints = useMemo(
    () => project(details ? routes : null, drivers, mode, query, filter, reasons),
    [project, routes, drivers, mode, query, details, filter, reasons],
  );
  return { index, ...resultPoints, error: result.error };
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
      <WindowRows
        rows={points}
        key={JSON.stringify([filter, reasons, query])}
        keyOf={(p) => p.key}
        estimate={(p) => 54 + 24 * (p.exceptions?.length ?? 0)}
        selected={selected}
        empty={
          (!!query || filter !== 'all' || reasons.length > 0) && (
            <div className="lr-empty">No matches</div>
          )
        }
      >
        {(p) => (
          <button
            className="lr-stop-row"
            data-row={p.key}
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
        )}
      </WindowRows>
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
