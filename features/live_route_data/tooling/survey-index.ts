// One index per measured street tile. Bins only narrow the search. The resolver
// still tests the original geometry, including holes, walls and other roofs.
import type { Point, polygons } from '../api/address.ts';

type Roof = ReturnType<typeof polygons>[number];
type Box = Roof['box'];
const bin = (v: number) => Math.max(0, Math.min(63, Math.floor(v / 64)));

function buckets<T>() {
  const cells = new Map<number, T[]>();
  function add(x: number, y: number, item: T) {
    const key = x * 64 + y;
    const group = cells.get(key);
    if (group) group.push(item);
    else cells.set(key, [item]);
  }
  const at = (x: number, y: number) => cells.get(x * 64 + y) ?? [];
  return { add, at };
}

export function pointIndex<T extends Point>(points: T[]) {
  const cells = buckets<T>();
  for (const p of points) cells.add(bin(p.x), bin(p.y), p);
  return (box: Box, margin = 0) => {
    const left = bin(box.left - margin),
      right = bin(box.right + margin);
    const top = bin(box.top - margin),
      bottom = bin(box.bottom + margin);
    if (left === right && top === bottom) return cells.at(left, top);
    if ((right - left + 1) * (bottom - top + 1) > points.length) return points;
    const hits: T[] = [];
    for (let x = left; x <= right; x++)
      for (let y = top; y <= bottom; y++) for (const p of cells.at(x, y)) hits.push(p);
    return hits;
  };
}

export function roofIndex(outlines: Roof[], margin: number) {
  const cells = buckets<Roof>();
  const large: Roof[] = [];
  for (const roof of outlines) {
    const { box } = roof;
    const left = bin(box.left - margin),
      right = bin(box.right + margin);
    const top = bin(box.top - margin),
      bottom = bin(box.bottom + margin);
    // Don't expand a large or clipped polygon into thousands of references.
    if ((right - left + 1) * (bottom - top + 1) > 64) large.push(roof);
    else
      for (let x = left; x <= right; x++) for (let y = top; y <= bottom; y++) cells.add(x, y, roof);
  }
  return (p: Point) => {
    const hits = cells.at(bin(p.x), bin(p.y));
    return large.length ? hits.concat(large) : hits;
  };
}
