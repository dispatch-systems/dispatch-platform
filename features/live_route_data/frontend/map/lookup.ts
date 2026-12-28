import { fetchAddressTile } from '../../api/client.js';
import type { MapOverlay } from '../../api/index.js';
import { buildings, streetTile } from './address.js';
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
  addition: MapOverlay | null = null,
) {
  const { x, y, point } = streetTile(lng, lat);
  signal.throwIfAborted();
  if (!recent || recent.template !== template || recent.x !== x || recent.y !== y) {
    const data = await buildingTile(template, x, y, signal);
    signal.throwIfAborted();
    recent = { template, x, y, select: buildings({ x, y, data }) };
  }
  const roof = recent.select(point);
  if (!roof) return;
  const inside =
    addition &&
    matchesEdition(addition, template) &&
    x >= addition.bounds[0]! &&
    y >= addition.bounds[1]! &&
    x <= addition.bounds[2]! &&
    y <= addition.bounds[3]!;
  const [addresses, numbers] = await Promise.all([
    Promise.all(
      roof.addresses.map(({ x, y }) =>
        fetchAddressTile(version, x, y, signal, inside ? addition.version : undefined),
      ),
    ),
    Promise.all(
      roof.numbers.map(async ({ x, y }) => ({
        x,
        y,
        data: await numberTile(version + '/16/' + x + '/' + y + '.mvt', signal),
      })),
    ),
  ]);
  signal.throwIfAborted();
  return roof.resolve(addresses, numbers);
}
