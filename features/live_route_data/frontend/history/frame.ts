// Same Web Mercator camera as Live Routes, north up. The survey grid is
// always zoom 14, including when a block is shown at building scale.
export const side = 16384;
export type XY = [number, number];
export type Rect = [number, number, number, number];
export const country: Rect = [2500, 5610, 5180, 7040];
export function lngLat(x: number, y: number): XY {
  return [
    (x / side) * 360 - 180,
    (Math.atan(Math.sinh(Math.PI * (1 - (2 * y) / side))) * 180) / Math.PI,
  ];
}
export function grid(lng: number, lat: number): XY {
  return [
    ((lng + 180) * side) / 360,
    ((1 - Math.asinh(Math.tan((lat * Math.PI) / 180)) / Math.PI) * side) / 2,
  ];
}
export function cell(id: number, x = 2048, y = 2048): XY {
  return [Math.floor(id / side) + x / 4096, (id % side) + y / 4096];
}
export type Frame = {
  left: number;
  top: number;
  scale: number;
  width: number;
  height: number;
  zoom: number;
};
export function frame(
  lng: number,
  lat: number,
  zoom: number,
  width: number,
  height: number,
): Frame {
  const [x, y] = grid(lng, lat),
    scale = 512 * 2 ** (zoom - 14);
  return {
    left: x - width / (2 * scale),
    top: y - height / (2 * scale),
    scale,
    width,
    height,
    zoom,
  };
}
export function viewport(v: Frame) {
  const floor = (n: number) => Math.max(0, Math.min(side - 1, Math.floor(n)));
  const x = floor(v.left),
    y = floor(v.top);
  const width = floor(v.left + v.width / v.scale) + 1 - x;
  const height = floor(v.top + v.height / v.scale) + 1 - y;
  const layer =
    v.zoom < 5.4
      ? 'states'
      : v.zoom < 10.5 || width > 64 || height > 64
        ? 'regions'
        : v.zoom < 15 || width * height > 12
          ? 'areas'
          : 'buildings';
  return { layer, query: 'x=' + x + '&y=' + y + '&width=' + width + '&height=' + height };
}
export function project(v: Frame, [x, y]: XY): XY {
  return [(x - v.left) * v.scale, (y - v.top) * v.scale];
}
