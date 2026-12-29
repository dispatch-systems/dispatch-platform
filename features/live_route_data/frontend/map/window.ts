import { markerSet, type Group, type Markers } from './markers.js';

type Bounds = [[number, number], [number, number]];

// Retain the complete map for fit, search, tooltips and selection. At street
// level only the buffered subset crosses into the map worker. A pan inside
// the buffer needs no new GeoJSON. Unchanged routes keep their filtered group.
export function markerWindow() {
  let region: Bounds | undefined;
  let cache = new WeakMap<Group, Group>();
  let last: Markers | undefined;
  let visible: Markers | undefined;
  return (markers: Markers, zoom: number, bounds?: Bounds) => {
    if (!bounds || zoom < 15 || markers.view !== 'all' || markers.count < 2000 || !markers.unique) {
      region = last = visible = undefined;
      return markers;
    }
    const [[west, south], [east, north]] = bounds;
    const dx = east - west;
    const dy = north - south;
    if (!(dx > 0 && dy > 0)) return markers;
    if (
      !region ||
      west - dx / 3 < region[0][0] ||
      east + dx / 3 > region[1][0] ||
      south - dy / 3 < region[0][1] ||
      north + dy / 3 > region[1][1] ||
      region[1][0] - region[0][0] > 7 * dx
    ) {
      region = [
        [west - dx, south - dy],
        [east + dx, north + dy],
      ];
      cache = new WeakMap();
      last = undefined;
    }
    if (last === markers && visible) return visible;
    const [[left, bottom], [right, top]] = region;
    const groups = new Map<string, Group>();
    for (const [key, group] of markers.groups) {
      let slice = cache.get(group);
      if (!slice) {
        const features = group.features.filter(
          ({
            geometry: {
              coordinates: [x, y],
            },
          }) => x >= left && x <= right && y >= bottom && y <= top,
        );
        slice =
          features.length === group.features.length
            ? group
            : {
                features,
                lookup: new Map(
                  features.map((f) => [f.properties.id, group.lookup.get(f.properties.id)!]),
                ),
              };
        cache.set(group, slice);
      }
      if (slice.features.length) groups.set(key, slice);
    }
    last = markers;
    visible = markerSet(markers.view, groups);
    return visible;
  };
}
