import { fetchAddressTile } from '../../api/client.js';
import type { MapOverlay } from '../../api/index.js';
import { buildings, streetTile } from './address.js';
import { buildingTile, numberTile, matchesEdition } from './tiles.js';

export async function lookup(
  template: string,
  version: string,
  lng: number,
  lat: number,
  signal: AbortSignal,
  addition: MapOverlay | null = null,
) {
  const { x, y, point } = streetTile(lng, lat);
  const data = await buildingTile(template, x, y, signal);
  signal.throwIfAborted();
  const roof = buildings({ x, y, data })(point);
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
  return roof.resolve(
    addresses,
    numbers,
    addresses.flatMap(({ x, y, extra }) => (extra?.byteLength ? [{ x, y, data: extra }] : [])),
  );
}
