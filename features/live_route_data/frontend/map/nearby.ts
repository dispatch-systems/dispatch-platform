import { addressPoints, type AddressTile } from '../../api/address.js';

export type Place = {
  street: string;
  locality: string;
  nearby?: { feet: number; lng: number; lat: number };
};

const extent = 4096;
const tiles = 32768;
const world = tiles * extent;
const limit = 500; // feet

// Search the same authorized zoom-15 point records that feed the building
// resolver. Do not retain addresses across selections or rely on label pixels.
export async function nearby(
  lng: number,
  lat: number,
  read: (x: number, y: number) => Promise<AddressTile>,
  signal: AbortSignal,
): Promise<Place | undefined> {
  const radians = (lat * Math.PI) / 180;
  const x = ((lng + 180) / 360) * world;
  const y = ((1 - Math.asinh(Math.tan(radians)) / Math.PI) * world) / 2;
  const feet = (40075016.68558 * Math.cos(radians)) / (world * 0.3048);
  // At US latitudes this is 500 ft. Even near the poles read at most four tiles.
  const radius = Math.min(limit / feet, extent / 2 - 1);
  const tx = Math.floor(x / extent),
    ty = Math.floor(y / extent);
  signal.throwIfAborted();
  const first = await read(tx, ty);
  type Candidate = {
    parkLine: string | undefined;
    street: string;
    locality: string;
    x: number;
    y: number;
    d: number;
  };
  const candidates = new Map<number, Candidate | null>();
  let slice = performance.now();
  let count = 0;
  async function collect(tile: AddressTile, shared: boolean) {
    signal.throwIfAborted();
    for (const p of addressPoints(tile, shared)) {
      // Give a pan or another press a chance to cancel unusually dense tiles.
      if (++count % 512 === 0 && performance.now() - slice >= 6) {
        await new Promise<void>((resolve) => setTimeout(resolve, 0));
        signal.throwIfAborted();
        slice = performance.now();
      }
      const px = tile.x * extent + p.x,
        py = tile.y * extent + p.y;
      const dx = px - x,
        dy = py - y;
      const d = dx * dx + dy * dy;
      if (d > radius * radius) continue;
      const key = (px - tx * extent) * world + (py - ty * extent);
      const other = candidates.get(key);
      const { number, street, city, state, zip } = p.properties;
      if (!number || !street || !city || !state || !zip || other === null) {
        candidates.set(key, null);
        continue;
      }
      const line = number + ' ' + street;
      const locality = city + ', ' + state + ' ' + zip;
      // An incomplete record or disagreement at this pin vetoes both sources.
      candidates.set(
        key,
        other && (other.street !== line || other.locality !== locality)
          ? null
          : {
              parkLine: other && other.parkLine !== p.parkLine ? undefined : p.parkLine,
              street: line,
              locality,
              x: px,
              y: py,
              d,
            },
      );
    }
  }
  function closest() {
    let best: Candidate | undefined;
    for (const c of candidates.values()) {
      if (
        c &&
        (!best ||
          c.d < best.d ||
          (c.d === best.d && (c.x < best.x || (c.x === best.x && c.y < best.y))))
      )
        best = c;
    }
    return best;
  }
  await collect(first, true);
  const local = closest();
  // Only cross an edge if the neighboring tile can beat the current answer.
  // Quantization can put two source records on the same tile edge. A veto
  // from the next tile can remove that point, so keep the full search then.
  const bound =
    local && !first.extra?.byteLength && local.x % extent && local.y % extent
      ? Math.sqrt(local.d)
      : radius;
  const jobs: Promise<AddressTile>[] = [];
  for (let i = tx - 1; i <= tx + 1; i++) {
    for (let j = ty - 1; j <= ty + 1; j++) {
      if (i === tx && j === ty) continue;
      if (i < 0 || j < 0 || i >= tiles || j >= tiles) continue;
      const dx = Math.max(0, i * extent - x, x - (i + 1) * extent);
      const dy = Math.max(0, j * extent - y, y - (j + 1) * extent);
      if (dx * dx + dy * dy <= bound * bound) jobs.push(read(i, j));
    }
  }
  const adjacent = await Promise.all(jobs);
  // Never mix private additions with a partial publication if a tile fell back
  // to public data while the user was making the selection.
  const shared = !!first.extra && adjacent.every((tile) => tile.extra);
  if (!shared && first.extra?.byteLength) {
    candidates.clear();
    await collect(first, false);
  }
  for (const tile of adjacent) await collect(tile, shared);
  const best = jobs.length ? closest() : local;
  if (!best) return;
  return {
    street: best.parkLine ?? best.street,
    locality: best.locality,
    nearby: {
      feet: Math.round(Math.sqrt(best.d) * feet),
      lng: (best.x / world) * 360 - 180,
      lat: (Math.atan(Math.sinh(Math.PI * (1 - (2 * best.y) / world))) * 180) / Math.PI,
    },
  };
}
