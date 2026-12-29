import { VectorTile, classifyRings, type VectorTileLayer } from '@mapbox/vector-tile';
import { PbfReader } from 'pbf';

export type Point = { x: number; y: number };
type Outline = Point[][];
type PointFeature = Point & {
  parkLine?: string;
  properties: Record<string, string | number | boolean>;
};
export type Tile = { x: number; y: number; data: ArrayBuffer };

// Everything is measured in the original 4096-unit street tile. Do not use
// the screen's symbol positions, which vary with label collision and zoom.
const extent = 4096;
// Projection onto a diagonal edge can leave a rounding error even for an exact hit.
const edgeTolerance = extent * Number.EPSILON * 2;

function inside(p: Point, rings: Outline) {
  let result = false;
  for (const ring of rings) {
    let a = ring[ring.length - 1]!;
    for (const b of ring) {
      if (a.y > p.y !== b.y > p.y && p.x < a.x + ((p.y - a.y) * (b.x - a.x)) / (b.y - a.y))
        result = !result;
      a = b;
    }
  }
  return result;
}

function nearWall(p: Point, rings: Outline, radius: number) {
  for (const ring of rings) {
    for (let i = 1; i < ring.length; i++) {
      const a = ring[i - 1]!,
        b = ring[i]!;
      const dx = b.x - a.x,
        dy = b.y - a.y;
      const t = Math.max(
        0,
        Math.min(1, ((p.x - a.x) * dx + (p.y - a.y) * dy) / (dx * dx + dy * dy || 1)),
      );
      if ((p.x - a.x - t * dx) ** 2 + (p.y - a.y - t * dy) ** 2 <= radius ** 2) return true;
    }
  }
  return false;
}

export function layer(data: ArrayBuffer, name: string) {
  return new VectorTile(new PbfReader(new Uint8Array(data))).layers[name];
}

export function* points(source: VectorTileLayer | undefined, offsetX = 0, offsetY = 0, scale = 1) {
  if (!source) return;
  for (let i = 0; i < source.length; i++) {
    const feature = source.feature(i);
    if (feature.type !== 1) continue;
    for (const part of feature.loadGeometry()) {
      for (const p of part) {
        yield {
          x: ((offsetX + p.x / source.extent) * extent) / scale,
          y: ((offsetY + p.y / source.extent) * extent) / scale,
          properties: feature.properties,
        };
      }
    }
  }
}

export type AddressTile = Tile & { extra?: ArrayBuffer | undefined };

// A park entry can change only the copy text of its matching public point.
// Keep the original street and number for all conflict and roof checks.
function parkLine(road: PointFeature['properties'], pair: PointFeature['properties']) {
  const clean = (value: unknown) =>
    String(value).trim().toUpperCase().replaceAll('.', '').replace(/ +/g, ' ');
  const { number, street, city, state, zip, parkNumber, parkStreet } = pair;
  if (
    typeof number === 'string' &&
    /^[1-9][0-9]{0,4}[A-Z]?$/.test(number) &&
    number === String(road.number).toUpperCase() &&
    street === clean(road.street) &&
    city === clean(road.city) &&
    state === clean(road.state) &&
    zip === road.zip &&
    typeof parkNumber === 'string' &&
    /^[1-9][0-9]{0,7}[A-Z]?$/.test(parkNumber) &&
    typeof parkStreet === 'string' &&
    /^[A-Z0-9][A-Z0-9 '—-]{0,74}[A-Z0-9]$/.test(parkStreet) &&
    parkStreet !== street
  )
    return parkNumber + ' ' + parkStreet + ' SPC ' + number;
}

export function* addressPoints(
  row: AddressTile,
  shared: boolean,
  dx = 0,
  dy = 0,
  scale = 1,
): Generator<PointFeature> {
  const extra =
    shared && row.extra?.byteLength
      ? new VectorTile(new PbfReader(new Uint8Array(row.extra))).layers
      : undefined;
  const base = points(layer(row.data, 'address'), dx, dy, scale);
  if (extra?.park) {
    // At zoom 14 both axes can be half-integers from a zoom-15 point.
    const key = (p: Point) => p.x * extent * 4 + p.y;
    const pairs = new Map<number, PointFeature['properties'] | null>();
    for (const p of points(extra.park, dx, dy, scale)) {
      const k = key(p);
      pairs.set(k, pairs.has(k) ? null : p.properties);
    }
    for (const p of base) {
      const pair = pairs.get(key(p));
      const line = pair && parkLine(p.properties, pair);
      yield line ? { ...p, parkLine: line } : p;
    }
  } else yield* base;
  yield* points(extra?.address, dx, dy, scale);
}

export function streetTile(lng: number, lat: number) {
  const x = ((lng + 180) / 360) * 16384;
  const y = (1 - Math.asinh(Math.tan((lat * Math.PI) / 180)) / Math.PI) * 8192;
  return {
    x: Math.floor(x),
    y: Math.floor(y),
    point: { x: (x - Math.floor(x)) * extent, y: (y - Math.floor(y)) * extent },
  };
}

function bounds(shape: Outline) {
  let left = Infinity,
    top = Infinity,
    right = -Infinity,
    bottom = -Infinity;
  for (const p of shape[0]!) {
    left = Math.min(left, p.x);
    top = Math.min(top, p.y);
    right = Math.max(right, p.x);
    bottom = Math.max(bottom, p.y);
  }
  return { left, top, right, bottom };
}

type Building = { shape: Outline; box: ReturnType<typeof bounds> };
function inBounds(box: Building['box'], p: Point, margin = 0) {
  return (
    p.x >= box.left - margin &&
    p.x <= box.right + margin &&
    p.y >= box.top - margin &&
    p.y <= box.bottom + margin
  );
}

export function contains({ box, shape }: Building, p: Point) {
  return inBounds(box, p) && inside(p, shape);
}

export function polygons(source: VectorTileLayer | undefined, dx = 0, dy = 0, scale = 1) {
  const outlines: Building[] = [];
  if (source) {
    for (let i = 0; i < source.length; i++) {
      for (const shape of classifyRings(source.feature(i).loadGeometry())) {
        if (scale !== 1 || source.extent !== extent)
          for (const ring of shape)
            for (const p of ring) {
              p.x = ((dx + p.x / source.extent) * extent) / scale;
              p.y = ((dy + p.y / source.extent) * extent) / scale;
            }
        outlines.push({ shape, box: bounds(shape) });
      }
    }
  }
  return outlines;
}

export function metre(y: number) {
  return (extent * 16384 * Math.cosh(Math.PI * (1 - (y + 0.5) / 8192))) / 40075016.68558;
}

// The offline survey decodes all child points once per street tile. An interactive
// selection still reads only the children that touch the selected roof.
export function buildings(
  tile: Tile,
  survey?: {
    streets: Building[];
    neighbors: (p: Point) => Building[];
    additions: Map<Tile, Building[]>;
    footprints: Building[];
    addresses: (box: Building['box'], margin: number) => PointFeature[];
    labels: (box: Building['box']) => PointFeature[];
  },
) {
  const streets = survey?.streets ?? polygons(layer(tile.data, 'building'));
  const base = survey ? [] : Array.from(points(layer(tile.data, 'housenumber')));
  const margin = metre(tile.y);
  // Only empty space (undefined) permits a nearby lookup. An ambiguous or
  // clipped building (null) must never turn into a different person's address.
  return (p: Point, supplement?: Tile) => {
    const gaps = (row: Tile) =>
      polygons(layer(row.data, 'footprint'), row.x - tile.x * 4, row.y - tile.y * 4, 4);
    const added = supplement ? (survey?.additions.get(supplement) ?? gaps(supplement)) : [];
    const outlines = (q: Point) => {
      const nearby = survey?.neighbors(q) ?? streets;
      return added.length ? nearby.concat(added) : nearby;
    };
    const hits = outlines(p).filter(
      (b) =>
        contains(b, p) ||
        (inBounds(b.box, p, edgeTolerance) && nearWall(p, b.shape, edgeTolerance)),
    );
    if (!hits.length) return;
    if (hits.length !== 1) return null;
    const building = hits[0]!;
    const { left, top, right, bottom } = building.box;
    // Street editions can move ahead of a published gap layer.
    const overlaps = ({ box }: Building) =>
      box.left <= right && box.right >= left && box.top <= bottom && box.bottom >= top;
    const gap = added.includes(building);
    if (gap && streets.some(overlaps)) return null;
    // Never decide from a clipped outline or an incomplete ring of nearby points.
    if (left <= margin || top <= margin || right >= extent - margin || bottom >= extent - margin)
      return null;
    const clearOfNeighbors = (q: Point, distance = 0) =>
      !outlines(q).some(
        (b) =>
          b !== building &&
          inBounds(b.box, q, distance) &&
          (inside(q, b.shape) || (distance > 0 && nearWall(q, b.shape, distance))),
      );
    const clearance = 3 * margin;
    const roomForClearance = Math.min(left, top, extent - right, extent - bottom) > clearance;
    function tiles(scale: number) {
      const result: Point[] = [];
      for (
        let x = Math.floor(((left - margin) * scale) / extent);
        x <= Math.floor(((right + margin) * scale) / extent);
        x++
      )
        for (
          let y = Math.floor(((top - margin) * scale) / extent);
          y <= Math.floor(((bottom + margin) * scale) / extent);
          y++
        )
          result.push({ x: tile.x * scale + x, y: tile.y * scale + y });
      return result;
    }
    function* details(rows: Tile[], scale: number, name: string) {
      for (const row of rows)
        yield* points(layer(row.data, name), row.x - tile.x * scale, row.y - tile.y * scale, scale);
    }
    function* lookup(rows: AddressTile[], shared: boolean) {
      for (const row of rows)
        yield* addressPoints(row, shared, row.x - tile.x * 2, row.y - tile.y * 2, 2);
    }
    return {
      addresses: tiles(2),
      numbers: tiles(4),
      resolve(addresses: AddressTile[], numbers: Tile[]) {
        // A roof can cross a tile edge during an edition switch. Keep private
        // points only if the *whole* selection came from the pinned version.
        // An empty buffer is a known empty tile. An absent one is public-only.
        const extra: Tile[] = [];
        for (const { x, y, extra: data } of addresses) {
          if (!data) {
            extra.length = 0;
            break;
          }
          if (data.byteLength) extra.push({ x, y, data });
        }
        const candidates: PointFeature[] = [];
        let needsInteriorLabel = false;
        for (const q of survey?.addresses(building.box, margin) ??
          lookup(addresses, extra.length > 0)) {
          if (!inBounds(building.box, q, margin)) continue;
          const near = nearWall(q, building.shape, margin);
          if (!contains(building, q)) {
            if (near) return;
            continue;
          }
          // A point near the inside wall can still identify an isolated house.
          // Never extend the outline, cross a courtyard or accept a point on the edge.
          if (near) {
            if (
              !roomForClearance ||
              building.shape.length !== 1 ||
              nearWall(q, building.shape, edgeTolerance)
            )
              return;
            needsInteriorLabel = true;
          }
          if (!clearOfNeighbors(q, near ? clearance : 0)) return;
          candidates.push(q);
        }
        if (!candidates.length) return;
        // Street hits fetch the gap layer alongside addresses. Check every
        // intersecting tile before accepting a roof from the newer edition.
        if (
          !gap &&
          (survey
            ? survey.footprints.some(overlaps)
            : numbers.some((row) => gaps(row).some(overlaps)))
        )
          return;
        const labels = (
          survey?.labels(building.box) ?? [
            ...base,
            ...details(numbers, 4, 'housenumber'),
            ...details(extra, 2, 'housenumber'),
          ]
        ).filter((q) => contains(building, q));
        if (!labels.length || labels.some((q) => !clearOfNeighbors(q))) return;
        const { number, street, city, state, zip } = candidates[0]!.properties;
        if (!number || !street || !city || !state || !zip) return;
        // A second provider can corroborate an address. Multiple units, any
        // incomplete point, or contradictory records make this roof ambiguous.
        if (
          new Set(candidates.map((q) => q.properties.local)).size !== candidates.length ||
          candidates.some(
            ({ properties: r }) =>
              r.number !== number ||
              r.street !== street ||
              r.city !== city ||
              r.state !== state ||
              r.zip !== zip,
          )
        )
          return;
        const key = (n: unknown) => String(n).toUpperCase().replaceAll(' ', '');
        if (labels.some((q) => key(q.properties.housenumber) !== key(number))) return;
        if (
          needsInteriorLabel &&
          (labels.length > 2 ||
            !labels.some(
              (q) => !nearWall(q, building.shape, margin) && clearOfNeighbors(q, margin),
            ))
        )
          return;
        const { x, y, parkLine } = candidates[0]!;
        const preferred =
          parkLine && candidates.every((q) => q.x === x && q.y === y && q.parkLine === parkLine);
        return {
          street: preferred ? parkLine : number + ' ' + street,
          locality: city + ', ' + state + ' ' + zip,
        };
      },
    };
  };
}
