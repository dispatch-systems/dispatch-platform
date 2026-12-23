import { card } from '../../game/card.js';
import type { Shared } from '../../game/about.js';
import { isRoundScores, scoresText, type RoundScores } from '../../game/scores.js';

/** The scores, and how much each cut took off, in percent: never a shape. */
export type CutScore = RoundScores & { shares: number[] };

function isCutScore(value: unknown): value is CutScore {
  if (!isRoundScores(value)) return false;
  const { shares } = value as CutScore;
  return (
    Array.isArray(shares) &&
    shares.length === 5 &&
    shares.every((share) => typeof share === 'number' && share >= 0 && share <= 50)
  );
}

/** How near each cut came, never the shapes. */
function draw(canvas: HTMLCanvasElement, result: CutScore) {
  const { c, box, glow, label } = card(canvas);
  const { number, streak, scores, shares } = result;
  const [white, dim, whole, off] = ['#fff8f5', '#d9b9b2', '#ff7560', '#23bcb0'];
  box(0, 0, 600, 400, 0, '#2b1714');
  glow(560, 30, 330, '#ff6f5966');
  c.fillStyle = whole;
  c.fill(new Path2D('M35 33 56 25 64 36 37 49Z'));
  c.fillStyle = off;
  c.fill(new Path2D('M39 55 67 42 69 56 54 67 42 63Z'));
  label('Slice', 82, 56, 31, white, 760, -1.4);
  label('#' + number, 557, 55, 24, dim, 630, -0.9, 'right');
  const total = scores.reduce((sum, p) => sum + p, 0);
  const shift = total < 10 ? 76 : total < 100 ? 38 : 0;
  label(String(total), 344 - shift, 178, 119, white, 800, -7, 'right');
  label('/ 500', 364 - shift, 174, 36, dim, 590, -1.6);
  scores.forEach((points, i) => {
    const x = 88 + 106 * i;
    label(String(points), x, 262, 40, white, 715, -1.6, 'center');
    const bar = c.createLinearGradient(x - 41, 0, x + 41, 0);
    bar.addColorStop(shares[i]! / 100, off);
    bar.addColorStop(shares[i]! / 100, whole);
    box(x - 41, 280, 82, 12, 4, bar);
  });
  box(36, 328, 528, 1, 0, '#ffffff30');
  label(streak + '-day streak', 36, 371, 21, white, 640, -0.65);
  label('Best cut ' + Math.max(...scores), 564, 371, 21, white, 640, -0.65, 'right');
}

export const share = (value: unknown): Shared | undefined =>
  isCutScore(value)
    ? {
        text: scoresText('✂️ Slice', value),
        card: { number: value.number, draw: (canvas) => draw(canvas, value) },
      }
    : undefined;
