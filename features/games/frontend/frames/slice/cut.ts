import type { SliceRound } from '../../../api/generated/SliceRound.js';

// How a line divides a shape. The server does the same sums (`backend/slice/cut.rs`) and
// keeps the score: these show a cut at once, before its answer. A shape sits in a square
// 4000 across.

export type Point = SliceRound['shape'][number];
export type Line = SliceRound['line'];
/** A side of the cut, and how much of the shape it is, in percent. */
export type Piece = { corners: Point[]; share: number };

export const ROUNDS = [
  { goal: 50, name: 'Half', ask: 'Cut it in half' },
  { goal: 50, name: 'Half', ask: 'Cut it in half' },
  { goal: 100 / 3, name: 'Third', ask: 'Cut off a third' },
  { goal: 25, name: 'Quarter', ask: 'Cut off a quarter' },
  { goal: 20, name: 'Fifth', ask: 'Cut off a fifth' },
];
/** The least a cut takes off, in percent: any less and the line only grazed the shape. */
const LEAST = 0.5;

export const lengthOf = ([a, b]: Line) => Math.hypot(b[0] - a[0], b[1] - a[1]);

/** Twice the area the corners enclose, less than zero when they run the other way around. */
const area = (corners: Point[]) =>
  corners.reduce((sum, p, i) => {
    const q = corners[(i + 1) % corners.length]!;
    return sum + p[0] * q[1] - p[1] * q[0];
  }, 0);

/** The corners of what lies on one side of the line. Turned around, it gives the other's. */
function side(shape: Point[], [a, b]: Line) {
  const from = (p: Point) => (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0]);
  return shape.flatMap((p, i) => {
    const q = shape[(i + 1) % shape.length]!;
    const [at, next] = [from(p), from(q)];
    const kept = at >= 0 ? [p] : [];
    if (at * next < 0) {
      const t = at / (at - next);
      kept.push([p[0] + t * (q[0] - p[0]), p[1] + t * (q[1] - p[1])]);
    }
    return kept;
  });
}

/** The two pieces a line makes, the smaller first, or none when it misses the shape. */
export function cut(shape: Point[], [a, b]: Line): [Piece, Piece] | undefined {
  const corners = side(shape, [a, b]);
  const share = (100 * area(corners)) / area(shape);
  const one = { corners, share };
  const other = { corners: side(shape, [b, a]), share: 100 - share };
  const pieces: [Piece, Piece] = share <= 50 ? [one, other] : [other, one];
  return pieces[0].share >= LEAST ? pieces : undefined;
}

/** How much of its shape a round's smaller piece came to, in percent. */
export const shareOf = ({ shape, line }: SliceRound) => cut(shape, line)?.[0].share ?? 0;

/** What the smaller piece scores: 8 points off for each percent it is from the goal. */
export const score = (share: number, goal: number) =>
  Math.max(0, Math.round(100 - 8 * Math.abs(share - goal)));

/** The same line in whole numbers, from one side of the square to the other. */
export function across([a, b]: Line): Line {
  const length = lengthOf([a, b]);
  const [x, y] = [(b[0] - a[0]) / length, (b[1] - a[1]) / length];
  const middle = (2000 - a[0]) * x + (2000 - a[1]) * y;
  const at = (along: number): Point => [Math.round(a[0] + x * along), Math.round(a[1] + y * along)];
  return [at(middle - 2150), at(middle + 2150)];
}

/** Where a piece has the most room for its label, which is three times as wide as it is tall. */
export function roomiest(corners: Point[]): Point {
  const flat = corners.map(([x, y]): Point => [x / 3, y]);
  const edges = flat.map((p, i) => [p, flat[(i + 1) % flat.length]!] as const);
  let best = flat[0]!;
  let most = 0;
  for (let x = 100; x < 1270; x += 30)
    for (let y = 300; y < 3800; y += 90) {
      let inside = false;
      let room = Infinity;
      for (const [p, q] of edges) {
        const [dx, dy] = [q[0] - p[0], q[1] - p[1]];
        if (p[1] > y !== q[1] > y && x < (dx * (y - p[1])) / dy + p[0]) inside = !inside;
        const along = ((x - p[0]) * dx + (y - p[1]) * dy) / (dx * dx + dy * dy || 1);
        const t = Math.max(0, Math.min(1, along));
        room = Math.min(room, Math.hypot(x - p[0] - t * dx, y - p[1] - t * dy));
      }
      if (inside && room > most) [best, most] = [[x, y], room];
    }
  return [best[0] * 3, best[1]];
}
