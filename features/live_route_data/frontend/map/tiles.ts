import {
  addProtocol,
  setWorkerUrl,
  type RequestParameters,
  type VectorSourceSpecification,
} from 'maplibre-gl';
import { overlayTile } from '../../api/map-data.js';
import type { MapOverlay } from '../../api/index.js';
import workerUrl from 'maplibre-gl/dist/maplibre-gl-worker.mjs?worker&url';
import { mergeDemoChildren } from './demo-tiles.js';

setWorkerUrl(workerUrl);

const files = import.meta.glob<string>('./tiles/*.pbf', {
  eager: true,
  query: '?url',
  import: 'default',
});

const MIN_X = 2893;
const MAX_X = 2896;
const MIN_Y = 5980;
const MAX_Y = 5982;
const DEMO_MIN_ZOOM = 10;

const tileLon = (x: number, z: number) => (x / 2 ** z) * 360 - 180;
const tileLat = (y: number, z: number) =>
  (Math.atan(Math.sinh(Math.PI * (1 - (2 * y) / 2 ** z))) * 180) / Math.PI;

export const sampleBounds: [[number, number], [number, number]] = [
  [tileLon(MIN_X, 14), tileLat(MAX_Y + 1, 14)],
  [tileLon(MAX_X + 1, 14), tileLat(MIN_Y, 14)],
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

function loadDemoZ14(x: number, y: number): Promise<ArrayBuffer> | undefined {
  const asset = files['./tiles/' + x + '_' + y + '.pbf'];
  if (!asset) return undefined;
  let pending = demoCache.get(asset);
  if (!pending) {
    pending = decodeDemoTile(asset).catch((error) => {
      demoCache.delete(asset);
      throw error;
    });
    demoCache.set(asset, pending);
  }
  return pending;
}

function loadDemoTile(z: number, x: number, y: number): Promise<ArrayBuffer> {
  if (z === 14) {
    return loadDemoZ14(x, y) ?? Promise.resolve(new ArrayBuffer(0));
  }
  const key = `${z}/${x}/${y}`;
  let pending = demoCache.get(key);
  if (pending) return pending;
  const scale = 2 ** (14 - z);
  const startX = Math.max(MIN_X, x * scale);
  const endX = Math.min(MAX_X, (x + 1) * scale - 1);
  const startY = Math.max(MIN_Y, y * scale);
  const endY = Math.min(MAX_Y, (y + 1) * scale - 1);
  if (startX > endX || startY > endY) return Promise.resolve(new ArrayBuffer(0));
  const jobs: Array<Promise<{ x: number; y: number; data: ArrayBuffer }>> = [];
  for (let cx = startX; cx <= endX; cx++) {
    for (let cy = startY; cy <= endY; cy++) {
      const tile = loadDemoZ14(cx, cy);
      if (tile) jobs.push(tile.then((data) => ({ x: cx, y: cy, data })));
    }
  }
  pending = Promise.all(jobs)
    .then((children) => mergeDemoChildren(z, x, y, children))
    .catch((error) => {
      demoCache.delete(key);
      throw error;
    });
  demoCache.set(key, pending);
  return pending;
}

let protocolRegistered = false;
function registerDemoProtocol() {
  if (protocolRegistered) return;
  protocolRegistered = true;
  addProtocol('demo', async (params) => {
    const match = /^demo:\/\/(\d+)\/(\d+)\/(\d+)\.pbf$/.exec(params.url);
    if (!match) return { data: new ArrayBuffer(0) };
    const z = Number(match[1]);
    const x = Number(match[2]);
    const y = Number(match[3]);
    if (z < DEMO_MIN_ZOOM || z > 14) return { data: new ArrayBuffer(0) };
    const buffer = await loadDemoTile(z, x, y);
    return { data: buffer.slice(0) };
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
      minzoom: DEMO_MIN_ZOOM,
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

// The display renderer subdivides overzoomed tiles. Read the original footprint
// for a selection so a multi-address building cannot look like a single house.
export async function buildingTile(template: string, x: number, y: number, signal: AbortSignal) {
  if (template === 'demo://{z}/{x}/{y}.pbf') return loadDemoTile(14, x, y);
  const url = template.replace('{z}', '14').replace('{x}', String(x)).replace('{y}', String(y));
  const response = await fetch(url, {
    credentials: 'omit',
    referrerPolicy: 'no-referrer',
    redirect: 'error',
    signal,
  });
  if (!response.ok) throw new Error('Map unavailable');
  return response.arrayBuffer();
}

export async function numberTile(path: string, signal: AbortSignal) {
  const response = await fetch('/map-tiles/house-numbers/' + path, {
    credentials: 'omit',
    referrerPolicy: 'no-referrer',
    redirect: 'error',
    signal,
  });
  if (!response.ok || response.headers.get('content-type') !== 'application/vnd.mapbox-vector-tile')
    throw new Error('Numbers unavailable');
  return response.arrayBuffer();
}

// A separate source lets MapLibre schedule and cancel visible tiles without delaying streets.
// Keep session cookies out of the public cache and treat an unavailable overlay as an empty tile.
addProtocol('house-numbers', async ({ url }, controller) => {
  const path = url.slice('house-numbers://'.length);
  try {
    return { data: await numberTile(path, controller.signal) };
  } catch {
    controller.signal.throwIfAborted();
  }
  return { data: new ArrayBuffer(0) };
});

export function matchesEdition(privateMap: MapOverlay, template: string) {
  return privateMap.edition === 'demo'
    ? template.startsWith('demo://')
    : template.startsWith('https://tiles.openfreemap.org/planet/' + privateMap.edition + '/');
}

export function overlaySource(privateMap: MapOverlay): VectorSourceSpecification {
  const [left, top, right, bottom] = privateMap.bounds;
  return {
    type: 'vector',
    tiles: [`dispatch-numbers://${privateMap.version}/{z}/{x}/{y}`],
    minzoom: 14,
    maxzoom: 14,
    bounds: [
      tileLon(left!, 14),
      tileLat(bottom! + 1, 14),
      tileLon(right! + 1, 14),
      tileLat(top!, 14),
    ],
  };
}

addProtocol('dispatch-numbers', async ({ url }, controller) => {
  const parts = /^dispatch-numbers:\/\/([a-f0-9]{32})\/14\/(\d+)\/(\d+)$/.exec(url);
  if (parts) {
    try {
      return {
        data: await overlayTile(
          parts[1]!,
          14,
          Number(parts[2]),
          Number(parts[3]),
          controller.signal,
        ),
      };
    } catch {
      controller.signal.throwIfAborted();
    }
  }
  return { data: new ArrayBuffer(0) };
});
