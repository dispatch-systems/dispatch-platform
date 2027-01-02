import type { Ink } from '../../api/electronic.js';
type Point = Ink[number][number];
type Bounds = Pick<DOMRect, 'left' | 'top' | 'width' | 'height'>;
export function point(x: number, y: number, rect: Bounds): Point {
  const axis = (value: number, span: number, limit: number) =>
    Math.min(limit, Math.max(0, Math.round((value * limit) / (span || 1))));
  return [axis(x - rect.left, rect.width, 300), axis(y - rect.top, rect.height, 100)];
}
export function extend(ink: Ink, next: Point, begin = false): Ink {
  if (ink.reduce((n, line) => n + line.length, 0) >= 2048) return ink;
  const line = ink.at(-1);
  if (begin || !line) return [...ink, [next]];
  const last = line.at(-1);
  if (last && last[0] === next[0] && last[1] === next[1]) return ink;
  return [...ink.slice(0, -1), [...line, next]];
}
