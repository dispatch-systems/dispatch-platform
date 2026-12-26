import {
  addProtocol,
  setWorkerUrl,
  type RequestParameters,
  type VectorSourceSpecification,
} from 'maplibre-gl';
import workerUrl from 'maplibre-gl/dist/maplibre-gl-worker.mjs?worker&url';
import streetLines from './streets.json';

setWorkerUrl(workerUrl);

const files = import.meta.glob<string>('./tiles/*.pbf', {
  eager: true,
  query: '?url',
  import: 'default',
});

const tileLon = (x: number, z: number) => (x / 2 ** z) * 360 - 180;
const tileLat = (y: number, z: number) =>
  (Math.atan(Math.sinh(Math.PI * (1 - (2 * y) / 2 ** z))) * 180) / Math.PI;

export const sampleBounds: [[number, number], [number, number]] = [
  [tileLon(2893, 14), tileLat(5983, 14)],
  [tileLon(2897, 14), tileLat(5980, 14)],
];

const demoCache = new Map<string, Promise<ArrayBuffer>>();

async function decodeDemoTile(url: string) {
  const response = await fetch(url, { credentials: 'same-origin' });
  if (!response.ok) throw new Error('Map unavailable');
  const data = await response.arrayBuffer();
  const bytes = new Uint8Array(data);
  if (bytes[0] !== 0x1f || bytes[1] !== 0x8b) return data;
  return new Response(
    new Blob([data]).stream().pipeThrough(new DecompressionStream('gzip')),
  ).arrayBuffer();
}

let protocolRegistered = false;
function registerDemoProtocol() {
  if (protocolRegistered) return;
  protocolRegistered = true;
  addProtocol('demo', async (params) => {
    const match = /^demo:\/\/(\d+)\/(\d+)\/(\d+)\.pbf$/.exec(params.url);
    const asset = match ? files['./tiles/' + match[2] + '_' + match[3] + '.pbf'] : undefined;
    if (!asset) return { data: new ArrayBuffer(0) };
    let pending = demoCache.get(asset);
    if (!pending) {
      pending = decodeDemoTile(asset).catch((error) => {
        demoCache.delete(asset);
        throw error;
      });
      demoCache.set(asset, pending);
    }
    return { data: (await pending).slice(0) };
  });
}

// Only the public basemap tile index goes to OpenFreeMap. No cookies, referring URL,
// geocoding requests or driver/stop payloads leave the dashboard.
export function transformTileRequest(url: string): RequestParameters {
  if (url.startsWith('https://tiles.openfreemap.org/')) {
    return { url, credentials: 'same-origin', referrerPolicy: 'no-referrer' };
  }
  return { url };
}

async function liveTiles(signal: AbortSignal) {
  const response = await fetch('https://tiles.openfreemap.org/planet', {
    signal,
    credentials: 'omit',
    referrerPolicy: 'no-referrer',
    redirect: 'error',
  });
  if (!response.ok) throw new Error('Map unavailable');
  const data: unknown = await response.json();
  const template: unknown =
    data &&
    typeof data === 'object' &&
    'tiles' in data &&
    Array.isArray(data.tiles) &&
    data.tiles[0];
  if (
    typeof template !== 'string' ||
    !/^https:\/\/tiles\.openfreemap\.org\/planet\/[a-zA-Z0-9_-]+\/\{z\}\/\{x\}\/\{y\}\.pbf$/.test(
      template,
    )
  )
    throw new Error('Map unavailable');
  return template;
}

export async function tileSource(
  fixture: boolean,
  signal: AbortSignal,
): Promise<VectorSourceSpecification> {
  if (fixture) {
    registerDemoProtocol();
    return {
      type: 'vector',
      tiles: ['demo://{z}/{x}/{y}.pbf'],
      minzoom: 14,
      maxzoom: 14,
      bounds: [sampleBounds[0][0], sampleBounds[0][1], sampleBounds[1][0], sampleBounds[1][1]],
    };
  }
  const template = await liveTiles(signal);
  signal.throwIfAborted();
  return {
    type: 'vector',
    tiles: [template],
    minzoom: 0,
    maxzoom: 14,
  };
}

export function interFontUrl() {
  const link = document.querySelector<HTMLLinkElement>('link[rel="preload"][as="font"]');
  return link?.href || new URL('/fonts/inter.woff2', location.href).href;
}

let cachedDemoRoads:
  | {
      type: 'FeatureCollection';
      features: Array<{
        type: 'Feature';
        geometry: { type: 'LineString'; coordinates: [[number, number], [number, number]] };
        properties: Record<string, never>;
      }>;
    }
  | undefined;

/** Low-zoom fallback roads for the offline demo when zoomed below its bundled z14 tiles. */
export function demoOverviewRoads() {
  if (!cachedDemoRoads) {
    cachedDemoRoads = {
      type: 'FeatureCollection',
      features: streetLines.map(([, x, y, u, v]) => ({
        type: 'Feature',
        geometry: {
          type: 'LineString',
          coordinates: [
            [tileLon(Number(x), 14), tileLat(Number(y), 14)],
            [tileLon(Number(u), 14), tileLat(Number(v), 14)],
          ],
        },
        properties: {},
      })),
    };
  }
  return cachedDemoRoads;
}
