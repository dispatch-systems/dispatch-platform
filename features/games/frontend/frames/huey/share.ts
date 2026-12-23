import { card } from '../../game/card.js';
import type { Shared } from '../../game/about.js';
import { isRoundScores, scoresText, type RoundScores } from '../../game/scores.js';

function draw(canvas: HTMLCanvasElement, { number, streak, scores }: RoundScores) {
  const { c, box, glow, label, sparkle, white, dim } = card(canvas);
  box(0, 0, 600, 400, 0, '#181d2d');
  glow(548, 64, 268, '#59419b4a');
  glow(46, 240, 213, '#1f63833d');
  for (const [angle, color] of [
    [-0.34, '#32ceaf'],
    [0.34, '#ffb840'],
    [0, '#fa566f'],
  ] as const) {
    c.save();
    c.translate(52, 57);
    c.rotate(angle);
    box(-12, -30, 24, 32, 4, 'white');
    box(-10, -28, 20, 21, 2, color);
    c.restore();
  }
  label('Huey', 82, 56, 31, 'white', 760, -1.65);
  label('#' + number, 557, 55, 24, '#ccd2ed', 630, -0.9, 'right');
  const total = scores.reduce((sum, p) => sum + p, 0);
  const shift = total < 10 ? 76 : total < 100 ? 38 : 0;
  label(String(total), 344 - shift, 177, 119, 'white', 800, -7, 'right');
  label('/ 500', 364 - shift, 173, 36, dim, 590, -1.6);
  sparkle(78, 137, 13, '#ffcd65');
  sparkle(56, 159, 5, '#f7dc97');
  sparkle(507, 118, 12, '#9eabff');
  sparkle(528, 136, 5, 'white');
  scores.forEach((points, i) => {
    const x = 88 + 106 * i;
    if (i) box(x - 53, 225, 1, 66, 0, '#ffffff2b');
    label('R' + (i + 1), x, 240, 18, dim, 600, 0.65, 'center');
    label(String(points), x, 291, 46, white, 715, -1.8, 'center');
  });
  box(36, 328, 528, 1, 0, '#ffffff30');
  box(288, 348, 1, 29, 0, '#a5b0cd');
  c.fillStyle = '#ff7844';
  c.fill(
    new Path2D(
      'M73 349 C74 355 83 358 83 365 A10 10 0 1 1 64 361 Q65 359 67 361 Q72 366 70 357 Q69 353 73 349',
    ),
  );
  c.strokeStyle = '#ffbb30';
  c.lineWidth = 2.3;
  c.lineJoin = 'round';
  c.lineCap = 'round';
  c.stroke(
    new Path2D(
      'M335 353 H349 V361 A7 7 0 0 1 335 361 Z M335 355 H331 Q330 363 335 363 M349 355 H353 Q354 363 349 363 M342 368 V373 M337 373 H347',
    ),
  );
  label(streak + '-day streak', 96, 371, 21, white, 640, -0.65, 'left', 178);
  label('Best match', 365, 371, 21, white, 620, -0.65);
  label(String(Math.max(...scores)), 524, 371, 22, white, 780, -0.85, 'right');
  label('/100', 526, 371, 17, dim, 580, -0.5);
}

export const share = (value: unknown): Shared | undefined =>
  isRoundScores(value)
    ? {
        text: scoresText('🎨 Huey', value),
        card: { number: value.number, draw: (canvas) => draw(canvas, value) },
      }
    : undefined;
