import type { LiveDriver, LiveMapStop, LiveStop } from '../../api/index.js';
import type { FleetMode } from '../../api/client.js';
import type { FleetGroups, FleetPoint } from '../fleet-points.js';
import {
  initials,
  nextStop,
  pace,
  paceLabel,
  stopState,
  valid,
  type Pace,
  type StopState,
} from '../model.js';
import type { MarkerFeature, MarkerCollection } from './style.js';

export type MarkerRecord = {
  id: string;
  kind: 'driver' | 'van' | 'stop';
  lngLat: [number, number];
  title: string;
  packages?: number;
  lastSeen?: number;
  stop?: LiveStop;
  point?: FleetPoint;
  feature: MarkerFeature;
};

const PACE_COLORS: Record<Pace, { color: string; textColor: string }> = {
  ahead: { color: '#2c9f93', textColor: '#032522' },
  onTime: { color: '#2c9f93', textColor: '#032522' },
  risk: { color: '#fcc201', textColor: '#513601' },
  behind: { color: '#ee5a46', textColor: '#290803' },
  done: { color: '#0085b3', textColor: '#ffffff' },
  unknown: { color: '#687280', textColor: '#ffffff' },
};

const STATE_COLORS: Record<StopState, string> = {
  left: '#088357',
  issue: '#d42f42',
  completed: '#687280',
};

function group(
  mode: FleetMode,
  stops: LiveStop[],
  fleetDrivers?: LiveDriver[],
  driver?: LiveDriver,
  overview?: FleetPoint[],
  cache?: WeakMap<FleetPoint, MarkerRecord>,
  opening?: LiveMapStop[],
) {
  const features: MarkerFeature[] = [];
  const lookup = new Map<string, MarkerRecord>();
  const nextId = nextStop(stops)?.id;
  for (const d of driver ? [driver] : (fleetDrivers ?? [])) {
    const position = d.position ?? d.lastKnown ?? null;
    if (!valid(position)) continue;
    const lastSeen = d.lastKnown ? (d.positionAt ?? undefined) : undefined;
    const lngLat: [number, number] = [position.longitude, position.latitude];
    const kind = driver ? 'van' : 'driver';
    const title = [d.name, d.route, paceLabel(d)].filter(Boolean).join(' · ');
    const palette = PACE_COLORS[pace(d)];
    const feature: MarkerFeature = {
      type: 'Feature',
      geometry: { type: 'Point', coordinates: lngLat },
      properties: {
        id: d.id,
        kind,
        label: initials(d.name),
        stale: lastSeen != null || undefined,
        color: palette.color,
        textColor: palette.textColor,
        priority: kind === 'van' ? 6 : 1,
      },
    };
    features.push(feature);
    lookup.set(d.id, { id: d.id, kind, lngLat, title, lastSeen, feature });
  }
  for (const s of overview ?? opening ?? stops) {
    const point = 'key' in s ? (s as FleetPoint) : undefined;
    const saved = point && cache?.get(point);
    if (saved) {
      features.push(saved.feature);
      lookup.set(saved.id, saved);
      continue;
    }
    if (!valid(s.position)) continue;
    const lngLat: [number, number] = [s.position.longitude, s.position.latitude];
    const state = 'state' in s ? s.state : stopState(s);

    const id = point?.key ?? s.id;
    const isNext = !point && s.id === nextId;
    const title = [point?.driver.route, s.number, s.address].filter(Boolean).join(' · ');
    const feature: MarkerFeature = {
      type: 'Feature',
      geometry: { type: 'Point', coordinates: lngLat },
      properties: {
        id,
        dense: (point && mode === 'all') || undefined,
        kind: 'stop',
        label: String(s.number),
        color: STATE_COLORS[state],
        textColor: '#ffffff',
        priority: isNext ? 5 : state === 'issue' ? 4 : state === 'left' ? 3 : 2,
        next: isNext || undefined,
      },
    };
    features.push(feature);
    const record: MarkerRecord = {
      id,
      kind: 'stop',
      lngLat,
      title,
      packages: 'packages' in s ? s.packages.length : undefined,
      stop: 'packages' in s ? s : undefined,
      point,
      feature,
    };
    if (point) cache?.set(point, record);
    lookup.set(id, record);
  }
  return { features, lookup };
}

export type Group = ReturnType<typeof group>;

// A route is immutable within the mounted map. The point list also changes
// when the driver label changes or the dispatcher filters its exceptions.
export function markerProjector() {
  const cache = new WeakMap<FleetPoint[], Group>();
  const pins = new WeakMap<FleetPoint, MarkerRecord>();
  return (
    mode: FleetMode,
    stops: LiveStop[],
    drivers?: LiveDriver[],
    driver?: LiveDriver,
    overview?: FleetGroups,
    opening?: LiveMapStop[],
  ) => {
    const groups = new Map<string, Group>();
    if (overview) {
      for (const [id, points] of overview) {
        let markers = cache.get(points);
        if (!markers) {
          markers = group(
            mode,
            [],
            undefined,
            undefined,
            points,
            mode === 'all' ? pins : undefined,
          );
          cache.set(points, markers);
        }
        groups.set(id, markers);
      }
    } else {
      groups.set('', group(mode, stops, drivers, driver, undefined, undefined, opening));
    }
    return markerSet(driver ? 'route' : mode, groups);
  };
}

export function markerSet(view: FleetMode | 'route', groups: Map<string, Group>) {
  let count = 0;
  let unique = true;
  for (const g of groups.values()) {
    count += g.features.length;
    if (g.features.length !== g.lookup.size) unique = false;
  }
  return {
    view,
    groups,
    count,
    unique,
    get(id: string) {
      for (const g of groups.values()) {
        const hit = g.lookup.get(id);
        if (hit) return hit;
      }
    },
    positions() {
      const positions = [];
      for (const g of groups.values()) {
        for (const {
          geometry: {
            coordinates: [longitude, latitude],
          },
        } of g.features) {
          positions.push({ longitude, latitude });
        }
      }
      return positions;
    },
    collection(): MarkerCollection {
      const features: MarkerFeature[] = [];
      for (const g of groups.values()) for (const f of g.features) features.push(f);
      return { type: 'FeatureCollection', features };
    },
  };
}

export type Markers = ReturnType<ReturnType<typeof markerProjector>>;

function samePin(a: MarkerFeature, b: MarkerFeature) {
  const x = a.properties,
    y = b.properties;
  return (
    a.geometry.coordinates[0] === b.geometry.coordinates[0] &&
    a.geometry.coordinates[1] === b.geometry.coordinates[1] &&
    x.kind === y.kind &&
    x.label === y.label &&
    x.color === y.color &&
    x.textColor === y.textColor &&
    x.priority === y.priority &&
    x.next === y.next &&
    x.stale === y.stale &&
    x.dense === y.dense
  );
}

// MapLibre replaces an existing id in 'add', invalidating both the old
// and new tile. Card text and package details live in the lookup alone.
export function markerDiff(before: Markers, after: Markers) {
  if (before.view !== after.view || !before.unique || !after.unique) return;
  const remove: string[] = [];
  const add: MarkerFeature[] = [];
  for (const [key, group] of before.groups) {
    const next = after.groups.get(key);
    if (next === group) continue;
    for (const id of group.lookup.keys()) if (!next?.lookup.has(id)) remove.push(id);
  }
  for (const [key, group] of after.groups) {
    const old = before.groups.get(key);
    if (old === group) continue;
    for (const [id, marker] of group.lookup) {
      const prior = old?.lookup.get(id);
      if (!prior || (prior !== marker && !samePin(prior.feature, marker.feature)))
        add.push(marker.feature);
    }
  }
  return { add, remove };
}
