import MVT from 'ol/format/MVT.js';
import VectorTileLayer from 'ol/layer/VectorTile.js';
import VectorTileSource from 'ol/source/VectorTile.js';
import VectorTile from 'ol/VectorTile.js';
import { createXYZ } from 'ol/tilegrid.js';
import { extend } from 'ol/extent.js';
import { streetStyle } from './style.js';

const files = import.meta.glob<string>('./tiles/*.pbf', {
  eager: true,
  query: '?url',
  import: 'default',
});
const grid = createXYZ({ minZoom: 14, maxZoom: 14, tileSize: 512 });
export const sampleExtent = extend(
  grid.getTileCoordExtent([14, 2893, 5980]),
  grid.getTileCoordExtent([14, 2896, 5982]),
);

const format = new MVT({
  layers: [
    'landcover',
    'landuse',
    'water',
    'building',
    'housenumber',
    'transportation',
    'transportation_name',
  ],
});

// Only the public basemap tile index goes to OpenFreeMap. No cookies, referring URL,
// geocoding requests or driver/stop payloads leave the dashboard.
async function read(url: string, signal: AbortSignal) {
  const response = await fetch(url, {
    signal,
    credentials: 'omit',
    referrerPolicy: 'no-referrer',
    redirect: 'error',
  });
  if (!response.ok) throw new Error('Map unavailable');
  return response;
}
async function liveTiles(signal: AbortSignal) {
  const data: unknown = await (await read('https://tiles.openfreemap.org/planet', signal)).json();
  const template =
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
async function dataFor(url: string, signal: AbortSignal) {
  const data = await (await read(url, signal)).arrayBuffer();
  if (new Uint8Array(data)[0] !== 31) return data;
  return new Response(
    new Blob([data]).stream().pipeThrough(new DecompressionStream('gzip')),
  ).arrayBuffer();
}
export async function streets(
  fixture: boolean,
  signal: AbortSignal,
  failed: (bad: boolean) => void,
) {
  const coverage = fixture
    ? {
        tileGrid: grid,
        tileUrlFunction: ([, x, y]: number[]) => files['./tiles/' + x + '_' + y + '.pbf'],
      }
    : { url: await liveTiles(signal), maxZoom: 14 };
  const source = new VectorTileSource({
    ...coverage,
    format,
    wrapX: false,
    tileLoadFunction(tile, url) {
      if (!(tile instanceof VectorTile)) return;
      tile.setLoader((extent, _resolution, projection) => {
        void dataFor(url, signal)
          .then((data) => {
            if (signal.aborted) return;
            tile.setFeatures(format.readFeatures(data, { extent, featureProjection: projection }));
          })
          .catch(() => tile.onError());
      });
    },
  });
  source.on('tileloaderror', () => {
    if (!signal.aborted) failed(true);
  });
  source.on('tileloadend', () => {
    if (!signal.aborted) failed(false);
  });
  const dark = () => document.documentElement.dataset.theme === 'dark';
  const layer = new VectorTileLayer({
    source,
    style: streetStyle(dark()),
    declutter: true,
    renderBuffer: 90,
  });
  const observer = new MutationObserver(() => layer.setStyle(streetStyle(dark())));
  observer.observe(document.documentElement, { attributes: true, attributeFilter: ['data-theme'] });
  signal.addEventListener(
    'abort',
    () => {
      observer.disconnect();
      layer.dispose();
      source.dispose();
    },
    { once: true },
  );
  return layer;
}
