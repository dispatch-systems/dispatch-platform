import type Map from 'ol/Map.js';
import { boundingExtent } from 'ol/extent.js';
import { fromLonLat } from 'ol/proj.js';
import { easeOut } from 'ol/easing.js';
import type { LivePoint } from '../../api/index.js';
import { valid } from '../model.js';

export const project = (point: LivePoint) => fromLonLat([point.longitude, point.latitude]);

export function duration(ms: number) {
  return window.matchMedia('(prefers-reduced-motion: reduce)').matches ? 0 : ms;
}

/** The camera moves. Every dot, including coincident stops, stays at its given coordinate. */
export function focus(map: Map, points: (LivePoint | null)[], single: boolean, animate: boolean) {
  const view = map.getView();
  const places = points.filter(valid).map(project);
  if (!places.length) return;
  const size = map.getSize();
  if (!size?.[0] || !size[1]) return;
  const compact = size[0] < 580 || size[1] < 470;
  const top = compact ? 66 : 86;
  const motion = animate ? duration(single ? 400 : 550) : 0;
  view.cancelAnimations();
  if (single) {
    const zoom = Math.max(view.getZoom() ?? 0, 18);
    view.animate({ center: places[0], zoom, duration: motion, easing: easeOut });
  } else {
    view.fit(boundingExtent(places), {
      padding: [top, compact ? 48 : 74, compact ? 36 : 54, compact ? 25 : 54],
      maxZoom: 17,
      duration: motion,
      easing: easeOut,
    });
  }
}
