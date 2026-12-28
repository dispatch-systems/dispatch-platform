import { fetchAddressTile } from '../../api/client.js';
import { overlayTile } from '../../api/map-data.js';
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
  const [addresses, numbers, extra] = await Promise.all([
    Promise.all(
      roof.addresses.map(async ({ x, y }) => ({
        x,
        y,
        data: await fetchAddressTile(version, x, y, signal),
      })),
    ),
    Promise.all(
      roof.numbers.map(async ({ x, y }) => ({
        x,
        y,
        data: await numberTile(version + '/16/' + x + '/' + y + '.mvt', signal),
      })),
    ),
    inside
      ? Promise.all(
          roof.addresses.map(async ({ x, y }) => ({
            x,
            y,
            data: await overlayTile(addition.version, 15, x, y, signal),
          })),
        ).catch(() => null)
      : [],
  ]);
  signal.throwIfAborted();
  const result = roof.resolve(addresses, numbers, extra ?? []);
  if (!result && !extra) throw new Error('Address unavailable');
  return result;
}
