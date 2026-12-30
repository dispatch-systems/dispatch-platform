import type { LngLatBoundsLike, Map as MapLibreMap } from 'maplibre-gl';
import type { LivePoint } from '../../api/index.js';
import { valid } from '../model.js';

export type CameraTarget = {
  center: [number, number];
  zoom: number;
};

const overview: LngLatBoundsLike = [
  [-125, 24],
  [-66.5, 49.5],
];

export function duration(ms: number) {
  return window.matchMedia('(prefers-reduced-motion: reduce)').matches ? 0 : ms;
}

const easeOut = (t: number) => 1 - (1 - t) ** 3;
const easeInOut = (t: number) => (t < 0.5 ? 4 * t * t * t : 1 - (-2 * t + 2) ** 3 / 2);

function boundsFor(points: LivePoint[]): LngLatBoundsLike {
  let west = Infinity;
  let east = -Infinity;
  let south = Infinity;
  let north = -Infinity;
  for (const p of points) {
    if (p.longitude < west) west = p.longitude;
    if (p.longitude > east) east = p.longitude;
    if (p.latitude < south) south = p.latitude;
    if (p.latitude > north) north = p.latitude;
  }
  return [
    [west, south],
    [east, north],
  ];
}

// A single pin uses a different center from a padded set of coincident pins.
export function frameKey(points: (LivePoint | null)[]) {
  const places = points.filter(valid);
  return JSON.stringify([places.length === 1, boundsFor(places)]);
}

export function moveCamera(
  map: MapLibreMap,
  target: CameraTarget,
  ms: number,
  easing: (t: number) => number = easeOut,
): CameraTarget | undefined {
  const actual = duration(ms);
  map.stop();
  if (actual <= 0) {
    map.jumpTo({ center: target.center, zoom: target.zoom });
    return undefined;
  }
  map.easeTo({ center: target.center, zoom: target.zoom, duration: actual, easing });
  return target;
}

// The fleet has a second row of controls. Measure it so wrapped counts
// and compact screens leave room for the topmost bubble.
function topInset(container: HTMLElement) {
  const controls = container.parentElement?.querySelector<HTMLElement>('.lr-map-top');
  const bottom = controls ? controls.offsetTop + controls.offsetHeight : 0;
  const limit = controls?.querySelector('.lr-reasons') ? 0.55 : 0.4;
  return Math.min(container.clientHeight * limit, bottom + 24);
}

/** The camera moves. Every dot, including coincident stops, stays at its given coordinate. */
export function focus(
  map: MapLibreMap,
  points: (LivePoint | null)[],
  animate: boolean,
): CameraTarget | undefined {
  const container = map.getContainer();
  const width = container.clientWidth;
  const height = container.clientHeight;
  if (!width || !height) return undefined;

  const places = points.filter(valid);
  const compact = width < 580 || height < 470;
  const top = topInset(container);
  const [right, bottom, left] = compact ? ([48, 36, 25] as const) : ([74, 54, 54] as const);
  let target: CameraTarget;
  if (places.length === 1) {
    target = { center: [places[0]!.longitude, places[0]!.latitude], zoom: 16 };
  } else {
    const bounds = places.length ? boundsFor(places) : overview;
    const camera = map.cameraForBounds(bounds, {
      padding: { top, right, bottom, left },
      maxZoom: 16,
    });
    if (!camera || !camera.center || camera.zoom == null) return undefined;
    const center = Array.isArray(camera.center)
      ? ([camera.center[0], camera.center[1]] as [number, number])
      : (['lng' in camera.center ? camera.center.lng : camera.center.lon, camera.center.lat] as [
          number,
          number,
        ]);
    target = { center, zoom: camera.zoom };
  }

  const far = Math.abs(target.zoom - map.getZoom()) > 3;
  return moveCamera(map, target, animate ? (far ? 900 : 550) : 0, far ? easeInOut : easeOut);
}

/** Pan to a covered stop, leaving visible stops alone. */
export function reveal(map: MapLibreMap, point: LivePoint): CameraTarget | undefined {
  const container = map.getContainer();
  const width = container.clientWidth;
  const height = container.clientHeight;
  if (!width || !height) return undefined;
  // A short phone expands the map on selection. Project into the new viewport
  // before the asynchronous resize observer runs.
  const card = container.parentElement?.querySelector<HTMLElement>('.lr-card-space');
  if (card && map.getCanvas().clientHeight !== height) map.resize();
  const lngLat: [number, number] = [point.longitude, point.latitude];
  const pixel = map.project(lngLat);
  const marginX = Math.min(48, width * 0.15);
  const marginTop = topInset(container);
  // Reserve the card's full footprint once, before the selected stop arrives.
  const viewportBottom = height - Math.min(48, height * 0.15);
  const bottom = card ? Math.min(viewportBottom, card.offsetTop - 26) : viewportBottom;
  if (
    pixel.x >= marginX &&
    pixel.x <= width - marginX &&
    pixel.y >= marginTop &&
    pixel.y <= viewportBottom &&
    (pixel.y <= bottom || (card && pixel.x > card.offsetLeft + card.offsetWidth + 20))
  ) {
    return undefined;
  }
  let center = lngLat;
  let zoom = map.getZoom();
  if (card) {
    const left = card.offsetLeft + card.offsetWidth;
    const beside = bottom < marginTop && width - left > 140;
    const x = beside ? (left + width - marginX) / 2 : width / 2;
    const y = (marginTop + (beside ? viewportBottom : bottom)) / 2;
    // The bundled demo has hard edges. Zoom just enough to keep its tiles
    // under the viewport when a pan alone would leave the pin behind the card.
    const bounds = map.getMaxBounds();
    let scale = 1;
    if (bounds?.contains(lngLat)) {
      const nw = map.project(bounds.getNorthWest());
      const se = map.project(bounds.getSouthEast());
      scale = Math.min(
        2 ** (map.getMaxZoom() - zoom),
        Math.max(
          1,
          x / (pixel.x - nw.x),
          (width - x) / (se.x - pixel.x),
          y / (pixel.y - nw.y),
          (height - y) / (se.y - pixel.y),
        ),
      );
      zoom += Math.log2(scale);
    }
    center = map
      .unproject([pixel.x + (width / 2 - x) / scale, pixel.y + (height / 2 - y) / scale])
      .toArray();
  }
  return moveCamera(map, { center, zoom }, 350, easeOut);
}
