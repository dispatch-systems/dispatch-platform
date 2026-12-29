import { fetchAddressTile } from '../../api/client.js';
import type { MapOverlay } from '../../api/index.js';
import { buildings, streetTile, type Tile } from '../../api/address.js';
import { nearby, type Place } from './nearby.js';
import { buildingTile, numberTile, matchesEdition } from './tiles.js';

// Only the last public street tile is retained. Repeated selections in one
// neighborhood skip both the street request and polygon decoding. Addresses
// still go through the server's permission checks on every selection.
let recent:
  { template: string; x: number; y: number; select: ReturnType<typeof buildings> } | undefined;

export async function lookup(
  template: string,
  version: string,
  lng: number,
  lat: number,
  signal: AbortSignal,
  addition: MapOverlay | null,
  rendered: boolean,
): Promise<Place | undefined> {
  const { x, y, point } = streetTile(lng, lat);
  signal.throwIfAborted();
  const overlay = addition && matchesEdition(addition, template) ? addition : null;
  const read = (a: number, b: number) => {
    const parentX = a >> 1,
      parentY = b >> 1;
    const inside =
      overlay &&
      parentX >= overlay.bounds[0]! &&
      parentY >= overlay.bounds[1]! &&
      parentX <= overlay.bounds[2]! &&
      parentY <= overlay.bounds[3]!;
    return fetchAddressTile(version, a, b, signal, inside ? overlay.version : undefined);
  };
  const numbers = async (x: number, y: number): Promise<Tile> => ({
    x,
    y,
    data: await numberTile(version + '/16/' + x + '/' + y + '.mvt', signal),
  });
  if (!recent || recent.template !== template || recent.x !== x || recent.y !== y) {
    const data = await buildingTile(template, x, y, signal);
    signal.throwIfAborted();
    recent = { template, x, y, select: buildings({ x, y, data }) };
  }
  const select = recent.select;
  let roof = select(point);
  let extra: Tile | undefined;
  if (roof === undefined) {
    // The number tile is also the map's cacheable public gap layer. Check its
    // original geometry even if rendering is still catching up with the click.
    extra = await numbers(x * 4 + Math.floor(point.x / 1024), y * 4 + Math.floor(point.y / 1024));
    signal.throwIfAborted();
    roof = select(point, extra);
    if (roof === undefined && !rendered) return nearby(lng, lat, read, signal);
  }
  if (!roof) return;
  const [addresses, labels] = await Promise.all([
    Promise.all(roof.addresses.map(({ x, y }) => read(x, y))),
    Promise.all(
      roof.numbers.map(({ x, y }) =>
        extra?.x === x && extra.y === y ? Promise.resolve(extra) : numbers(x, y),
      ),
    ),
  ]);
  signal.throwIfAborted();
  return roof.resolve(addresses, labels);
}
