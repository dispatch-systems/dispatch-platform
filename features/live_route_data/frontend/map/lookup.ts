import { fetchAddressTile } from '../../api/client.js';
import { buildings, streetTile } from './address.js';
import { buildingTile, numberTile } from './tiles.js';

export async function lookup(
  template: string,
  version: string,
  lng: number,
  lat: number,
  signal: AbortSignal,
) {
  const { x, y, point } = streetTile(lng, lat);
  const data = await buildingTile(template, x, y, signal);
  signal.throwIfAborted();
  const roof = buildings({ x, y, data })(point);
  if (!roof) return;
  const [addresses, numbers] = await Promise.all([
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
  ]);
  signal.throwIfAborted();
  return roof.resolve(addresses, numbers);
}
