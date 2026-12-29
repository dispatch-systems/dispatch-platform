// Stream one z14 cell at a time. Use the very same direct-match vetoes as
// Live Routes. Never call the nearby resolver or store shared address text.
import { createInterface } from 'node:readline';
import { gunzipSync } from 'node:zlib';
import {
  addressPoints,
  buildings,
  contains,
  layer,
  metre,
  points,
  polygons,
  type Point,
  type Tile,
} from '../api/address.ts';
import { pointIndex, roofIndex } from './survey-index.ts';

type Roof = ReturnType<typeof polygons>[number];
type Input = { x: number; y: number; streets: string; tiles: Record<string, string> };

function path(ring: Point[], scale = 1) {
  return (
    'M' +
    ring
      .map((p) => Math.round(p.x * scale * 4) / 4 + ',' + Math.round(p.y * scale * 4) / 4)
      .join(' ')
  );
}

// A centroid can be in a courtyard. Take the middle of the widest interior
// span on the middle scan line, including any holes in the even-odd test.
function interior({ box, shape }: Roof) {
  const y = (box.top + box.bottom) / 2;
  const edges: number[] = [];
  for (const ring of shape) {
    let a = ring[ring.length - 1]!;
    for (const b of ring) {
      if (a.y > y !== b.y > y) edges.push(a.x + ((y - a.y) * (b.x - a.x)) / (b.y - a.y));
      a = b;
    }
  }
  edges.sort((a, b) => a - b);
  let width = 0,
    x = 0;
  for (let i = 1; i < edges.length; i += 2) {
    const span = edges[i]! - edges[i - 1]!;
    if (span > width) {
      x = edges[i]! - span / 2;
      width = span;
    }
  }
  return width ? { x, y } : undefined;
}

function bytes(value?: string): ArrayBuffer {
  if (!value) return new ArrayBuffer(0);
  const data = Buffer.from(value, 'base64');
  return new Uint8Array(data[0] === 31 && data[1] === 139 ? gunzipSync(data) : data).buffer;
}
// One anchor per named road. Keep it on a long, readable segment and
// orient it with the line, independently of the map zoom.
function streetNames(tile: Tile) {
  const roads = layer(tile.data, 'transportation_name');
  const best = new Map<string, { length: number; anchor: [number, number, number] }>();
  if (!roads) return [];
  const scale = 4096 / roads.extent;
  for (let i = 0; i < roads.length; i++) {
    const road = roads.feature(i);
    const name = road.properties.name;
    if (road.type !== 2 || typeof name !== 'string' || !name || name.length > 60) continue;
    for (const line of road.loadGeometry()) {
      for (let j = 1; j < line.length; j++) {
        const a = line[j - 1]!,
          b = line[j]!;
        const dx = b.x - a.x,
          dy = b.y - a.y;
        const length = Math.hypot(dx, dy) * scale;
        const x = Math.round(((a.x + b.x) * scale) / 2),
          y = Math.round(((a.y + b.y) * scale) / 2);
        if (
          length < Math.max(100, name.length * 10) ||
          length <= (best.get(name)?.length ?? 0) ||
          x < 0 ||
          y < 0 ||
          x >= 4096 ||
          y >= 4096
        )
          continue;
        const angle = Math.round((Math.atan2(dy, dx) * 180) / Math.PI);
        best.set(name, { length, anchor: [x, y, ((angle + 270) % 180) - 90] });
      }
    }
  }
  return Array.from(best, ([name, { anchor }]) => [name, ...anchor]);
}

export function survey({ x, y, streets, tiles }: Input) {
  const tile = { x, y, data: bytes(streets) };
  const children = (n: number, z: number) =>
    Array.from({ length: n * n }, (_, i) => {
      const a = n * x + (i % n),
        b = n * y + Math.floor(i / n);
      return {
        x: a,
        y: b,
        data: bytes(tiles[z + '-' + a + '-' + b]),
        extra: bytes(tiles['shared-' + a + '-' + b]),
      };
    });
  const details = children(2, 15),
    numbers = children(4, 16);
  const read = (rows: Tile[], scale: number) =>
    rows.flatMap((row) =>
      Array.from(
        points(layer(row.data, 'housenumber'), row.x - x * scale, row.y - y * scale, scale),
      ),
    );
  const outlines = polygons(layer(tile.data, 'building'));
  const additions = new Map<Tile, Roof[]>();
  for (const row of numbers)
    additions.set(row, polygons(layer(row.data, 'footprint'), row.x - x * 4, row.y - y * 4, 4));
  const source = layer(tile.data, 'transportation');
  const roads: string[] = [];
  for (let i = 0; source && i < source.length; i++) {
    const feature = source.feature(i);
    if (feature.type === 2 && feature.properties.class !== 'path')
      for (const line of feature.loadGeometry()) roads.push(path(line, 4096 / source.extent));
  }
  const labels = read(numbers, 4);
  const base = [...read([tile], 1), ...labels];
  const shared = read([{ x, y, data: bytes(tiles.labels) }], 1);
  const extras = read(
    details.map((row) => ({ ...row, data: row.extra })),
    2,
  );
  const addresses = (all: boolean) =>
    details.flatMap((row) => Array.from(addressPoints(row, all, row.x - 2 * x, row.y - 2 * y, 2)));
  const publicPoints = pointIndex(addresses(false));
  const numbersOnRoof = pointIndex(base);
  const sharedPoints = pointIndex(shared);
  // All vetoes, including a competing roof within three metres, must see
  // candidates on the other side of a bin edge.
  const neighbors = roofIndex(outlines, 3 * metre(y));
  const geometry = {
    streets: outlines,
    neighbors,
    additions,
    footprints: [...additions.values()].flat(),
  };
  const original = buildings(tile, { ...geometry, addresses: publicPoints, labels: numbersOnRoof });
  const combined =
    shared.length || details.some((row) => row.extra.byteLength)
      ? buildings(tile, {
          ...geometry,
          addresses: pointIndex(addresses(true)),
          labels: pointIndex([...base, ...extras]),
        })
      : original;
  const roofs: [string, number, number, [string, string, string, string, boolean]][] = [];
  function assess(roof: Roof, supplement?: Tile) {
    const p = interior(roof);
    if (!p || p.x < 0 || p.y < 0 || p.x >= 4096 || p.y >= 4096) return;
    if (supplement && neighbors(p).some((s) => contains(s, p))) return;
    const onRoof = (q: Point) => contains(roof, q);
    const numbers = new Set(
      numbersOnRoof(roof.box)
        .filter(onRoof)
        .map((q) => String(q.properties.housenumber)),
    );
    const extra = sharedPoints(roof.box).some(onRoof);
    const match = combined(p, supplement);
    const direct = match?.resolve([], []);
    const publicMatch = combined === original ? direct : original(p, supplement)?.resolve([], []);
    const label = numbers.size === 1 ? [...numbers][0]! : '';
    const address =
      publicMatch &&
      publicMatch.street === direct?.street &&
      publicMatch.locality === direct.locality
        ? publicMatch.street + ', ' + publicMatch.locality
        : '';
    const status = !match
      ? 'boundary'
      : direct
        ? 'direct'
        : !numbers.size && !extra
          ? 'missing'
          : numbers.size > 1 || publicPoints(roof.box).some(onRoof)
            ? 'conflict'
            : 'number';
    const source =
      extra || (direct && !address)
        ? 'Shared additions'
        : supplement
          ? 'Public outline'
          : 'Public map';
    roofs.push([
      roof.shape.map((ring) => path(ring) + 'Z').join(''),
      Math.round(p.x),
      Math.round(p.y),
      [status, label, address, source, extra || numbers.size > 0],
    ]);
  }
  for (const roof of outlines) assess(roof);
  for (const [row, group] of additions) for (const roof of group) assess(roof, row);
  return { roads, roofs, names: streetNames(tile) };
}

if (import.meta.main)
  for await (const line of createInterface({ input: process.stdin })) {
    process.stdout.write(JSON.stringify(survey(JSON.parse(line) as Input)) + '\n');
  }
