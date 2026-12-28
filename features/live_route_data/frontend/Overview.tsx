import { useMemo } from 'react';
import { ArrowRight, MapPin, TriangleAlert, Users, X } from 'lucide-react';
import { SearchInput } from '../../../core/shell/frontend/ui/index.js';
import { useOverview, type FleetMode, type FleetView } from '../api/client.js';
import type { LiveDriver, LiveMapStop, LiveOverview } from '../api/index.js';
import type { demo } from './demo.js';
import type { HoverStore } from './hover.js';
import { formatReason, matchesDriver, states, stopState } from './model.js';

export type FleetPoint = LiveMapStop & { driver: LiveDriver; key: string };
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
  return { cursor: 'demo', updatedAt, loaded: drivers.length, left, completed, issues, routes };
}

export function useFleetMap(
  data: FleetView,
  sample: ReturnType<typeof demo> | null,
  mode: FleetMode,
  open: boolean,
  query: string,
) {
  const details = mode !== 'drivers' && !open;
  const local = useMemo(() => (sample ? example(sample, details) : undefined), [sample, details]);
  const result = useOverview(data, mode, !open);
  const index = local ?? result.data;
  const drivers = sample?.drivers ?? data.assignments;
  const points = useMemo(() => {
    if (!details || !index?.routes) return [];
    const byId = new Map(drivers.map((d) => [d.id, d]));
    const pins: FleetPoint[] = [];
    for (const route of index.routes) {
      const driver = byId.get(route.id);
      if (!driver || driver.assignmentAt !== route.assignmentAt) continue;
      const matched = !query || matchesDriver(driver, query);
      for (const stop of route.stops) {
        if (mode === 'issues' && stop.state !== 'issue') continue;
        if (
          !matched &&
          (mode !== 'issues' ||
            (!stop.address?.toLowerCase().includes(query) &&
              !String(stop.number).startsWith(query.replace(/^#/, '')) &&
              !stop.reason?.toLowerCase().replaceAll('_', ' ').includes(query)))
        )
          continue;
        pins.push({
          ...stop,
          driver,
          key: JSON.stringify([driver.id, driver.assignmentAt, stop.id]),
        });
      }
    }
    return pins;
  }, [index, drivers, mode, query, details]);
  return { index, points, error: result.error };
}

export function OverviewControls({
  mode,
  count,
  index,
  error,
  change,
}: {
  mode: FleetMode;
  count: number;
  index?: LiveOverview;
  error: string;
  change: (mode: FleetMode) => void;
}) {
  const total = index ? index.completed + index.left + index.issues : undefined;
  const counts = { drivers: count, all: total, issues: index?.issues };
  const all = index && index.loaded === count;
  const coverage = !count
    ? 'No live routes'
    : error
      ? 'Route data unavailable'
      : !index
        ? 'Loading…'
        : !all
          ? index.loaded + ' of ' + count + ' routes'
          : mode === 'issues' && !index.issues
            ? 'No issues'
            : !total
              ? 'No stops'
              : null;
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
          {index && (
            <span data-state="issue">
              Issues <b>{index.issues}</b>
            </span>
          )}
          {coverage && <small role="status">{coverage}</small>}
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
  query,
  search,
  select,
  hover,
  selected,
}: {
  points: FleetPoint[];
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
      <div className="lr-scroll" key={query}>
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
              {p.reason && <span className="lr-issue-tag">{formatReason(p.reason)}</span>}
            </span>
          </button>
        ))}
        {!!query && !points.length && <div className="lr-empty">No matches</div>}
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
        {point.reason ? formatReason(point.reason) : states[point.state]}
      </span>
      <button type="button" onClick={open}>
        Open route <ArrowRight size={15} />
      </button>
    </div>
  );
}
