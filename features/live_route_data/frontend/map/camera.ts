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

/** Pans to an off-screen stop without changing zoom; leaves on-screen stops alone. */
export function reveal(map: MapLibreMap, point: LivePoint): CameraTarget | undefined {
  const container = map.getContainer();
  const width = container.clientWidth;
  const height = container.clientHeight;
  if (!width || !height) return undefined;
  const lngLat: [number, number] = [point.longitude, point.latitude];
  const pixel = map.project(lngLat);
  const marginX = Math.min(48, width * 0.15);
  const marginTop = topInset(container);
  const card = container.parentElement?.querySelector<HTMLElement>('.lr-fleet-card');
  const viewportBottom = height - Math.min(48, height * 0.15);
  const bottom = card ? Math.min(viewportBottom, card.offsetTop - 20) : viewportBottom;
  if (
    pixel.x >= marginX &&
    pixel.x <= width - marginX &&
    pixel.y >= marginTop &&
    pixel.y <= viewportBottom &&
    (pixel.y <= bottom || (card && pixel.x > card.offsetLeft + card.offsetWidth + 20))
  ) {
    return undefined;
  }
  const center = card
    ? map.unproject([pixel.x, pixel.y + (height - marginTop - bottom) / 2]).toArray()
    : lngLat;
  return moveCamera(map, { center, zoom: map.getZoom() }, 350, easeOut);
}
