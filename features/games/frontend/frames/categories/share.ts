import { card } from '../../game/card.js';
import type { Shared } from '../../game/about.js';
import { symbols } from './board.js';

/** The color trace and the totals: never the puzzle's words. */
export type CategoryScore = {
  number: number;
  history: number[][];
  solved: number;
  streak: number;
  points: number;
  contrast: boolean;
};

function isCategoryScore(value: unknown): value is CategoryScore {
  if (!value || typeof value !== 'object') return false;
  const { number, streak, points, solved, history, contrast } = value as CategoryScore;
  return (
    Number.isSafeInteger(number) &&
    number > 0 &&
    Number.isSafeInteger(streak) &&
    streak >= 0 &&
    Number.isInteger(solved) &&
    solved >= 0 &&
    solved <= 4 &&
    [0, 25, 50, 75, 100].includes(points) &&
    typeof contrast === 'boolean' &&
    Array.isArray(history) &&
    history.length >= 4 &&
    history.length <= 7 &&
    history.every(
      (row) =>
        Array.isArray(row) &&
        row.length === 4 &&
        row.every((level) => Number.isInteger(level) && level >= 0 && level < 4),
    )
  );
}

function textOf(result: CategoryScore) {
  const { number, contrast, points, streak, solved, history } = result;
  const marks = contrast ? symbols : ['🟨', '🟩', '🟦', '🟪'];
  const trace = history.map((row) => row.map((i) => marks[i]).join('')).join('\n');
  return `Categories #${number} · ${solved}/4\n\n${trace}\n\n${points} pts · ${streak}-day streak`;
}

const colors = ['#ffd467', '#82deb0', '#94c5ff', '#c9acfa'];

function draw(canvas: HTMLCanvasElement, result: CategoryScore) {
  const { c, box, glow, label, sparkle, white, dim } = card(canvas);
  const { number, points, history, solved, streak, contrast } = result;
  box(0, 0, 600, 400, 0, '#181d2d');
  glow(500, 50, 350, '#7545ca59');
  glow(50, 360, 300, '#295e974d');

  function tile(level: number, x: number, y: number, size: number, marked: boolean) {
    box(x, y, size, size, size * 0.19, colors[level]!);
    if (!marked) return;
    // Draw the same four shapes as the cover without relying on symbol fonts.
    c.save();
    c.translate(x + size / 2, y + size / 2);
    c.scale(size / 40, size / 40);
    c.fillStyle = '#221c45';
    c.beginPath();
    if (level === 0) c.arc(0, 0, 9, 0, Math.PI * 2);
    if (level === 1) {
      c.moveTo(0, -10);
      c.lineTo(10, 8);
      c.lineTo(-10, 8);
    }
    if (level === 2) c.rect(-8, -8, 16, 16);
    if (level === 3) {
      c.rotate(Math.PI / 4);
      c.rect(-7, -7, 14, 14);
    }
    c.fill();
    c.restore();
  }

  c.save();
  c.translate(55, 54);
  c.rotate(-Math.PI / 18);
  colors.forEach((_, i) => tile(i, (i % 2) * 22 - 21, Math.floor(i / 2) * 22 - 21, 20, true));
  c.restore();
  label('Categories', 89, 65, 32, white, 760, -1.6);
  label('#' + number, 562, 64, 24, dim, 630, -0.9, 'right');
  box(36, 100, 528, 1, 0, '#ffffff30');

  label(String(points), 34, 236, 111, white, 800, -6);
  const end = 34 + c.measureText(String(points)).width;
  label('/ 100', end + 15, 233, 32, dim, 600, -1.4);
  label(solved + ' of 4 solved', 40, 287, 25, white, 650, -0.9);
  if (points === 100) {
    sparkle(242, 161, 13, colors[0]!);
    sparkle(265, 144, 6, white);
  }
  box(40, 316, 230, 1, 0, '#ffffff30');
  c.fillStyle = '#ff854c';
  c.fill(
    new Path2D('M51 336 C53 347 64 348 64 357 A12 12 0 1 1 42 350 Q44 347 46 352 Q50 357 51 346 Z'),
  );
  label(streak + '-day streak', 77, 365, 22, white, 640, -0.65, 'left', 210);

  const step = Math.min(56, 252 / history.length);
  const top = 246 - (step * history.length) / 2;
  history.forEach((row, i) =>
    row.forEach((level, j) =>
      tile(level, 451 + (j - 2) * step + 3, top + i * step + 3, step - 6, contrast),
    ),
  );
}

export const share = (value: unknown): Shared | undefined =>
  isCategoryScore(value)
    ? {
        text: textOf(value),
        card: { number: value.number, draw: (canvas) => draw(canvas, value) },
      }
    : undefined;
