import type Map from 'ol/Map.js';
import { boundingExtent } from 'ol/extent.js';
import { fromLonLat } from 'ol/proj.js';
import { easeOut, inAndOut } from 'ol/easing.js';
import type { LivePoint } from '../../api/index.js';
import { valid } from '../model.js';

export const project = (point: LivePoint) => fromLonLat([point.longitude, point.latitude]);

const overview = boundingExtent([fromLonLat([-125, 24]), fromLonLat([-66.5, 49.5])]);

export function duration(ms: number) {
  return window.matchMedia('(prefers-reduced-motion: reduce)').matches ? 0 : ms;
}

/** The camera moves. Every dot, including coincident stops, stays at its given coordinate. */
export function focus(map: Map, points: (LivePoint | null)[], single: boolean, animate: boolean) {
  const view = map.getView();
  const places = points.filter(valid).map(project);
  const size = map.getSize();
  if (!size?.[0] || !size[1]) return;
  const compact = size[0] < 580 || size[1] < 470;
  const top = compact ? 66 : 86;
  view.cancelAnimations();
  if (single) {
    const zoom = Math.max(view.getZoom() ?? 0, 18);
    view.animate({
      center: places[0],
      zoom,
      duration: animate ? duration(400) : 0,
      easing: easeOut,
    });
  } else {
    const extent = places.length ? boundingExtent(places) : overview;
    const [right, bottom, left] = compact ? ([48, 36, 25] as const) : ([74, 54, 54] as const);
    // OpenLayers interpolates resolution, so a long flight otherwise saves
    // most of its zoom for the last few frames. Ease in zoom levels instead.
    const target = view.getResolutionForExtent(extent, [
      Math.max(1, size[0] - left - right),
      Math.max(1, size[1] - top - bottom),
    ]);
    const ratio = Math.max(target, view.getResolutionForZoom(17)) / view.getResolution()!;
    const far = ratio < 1 / 8 || ratio > 8;
    view.fit(extent, {
      padding: [top, right, bottom, left],
      maxZoom: 17,
      duration: animate ? duration(far ? 900 : 550) : 0,
      easing: far ? (t) => (1 - ratio ** inAndOut(t)) / (1 - ratio) : easeOut,
    });
  }
}
