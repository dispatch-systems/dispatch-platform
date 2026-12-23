import { card } from '../../game/card.js';
import type { Shared } from '../../game/about.js';
import { isRoundScores, scoresText, type RoundScores } from '../../game/scores.js';
import states from './states.json';

/** The scores, and how many miles off each pin was: never which city it was for. */
export type PinScore = RoundScores & { miles: number[] };

function isPinScore(value: unknown): value is PinScore {
  if (!isRoundScores(value)) return false;
  const { miles } = value as PinScore;
  return (
    Array.isArray(miles) &&
    miles.length === 5 &&
    miles.every((away) => Number.isInteger(away) && away >= 0 && away < 4000)
  );
}

/** How near each pin came, never the cities. */
function draw(canvas: HTMLCanvasElement, result: PinScore) {
  const { c, box, glow, label } = card(canvas);
  const { number, streak, scores, miles } = result;
  const [white, dim] = ['#f4fff9', '#a9cdbd'];
  box(0, 0, 600, 400, 0, '#0d2a20');
  glow(560, 30, 330, '#1f9d6f55');
  c.save();
  c.translate(262, 38);
  c.scale(0.033, 0.033);
  c.fillStyle = '#ffffff12';
  for (const state of Object.values(states)) c.fill(new Path2D(state));
  c.restore();
  c.fillStyle = '#ff6650';
  c.fill(new Path2D('M52 66C48 54 37 47 37 38a15 15 0 0 1 30 0C67 47 56 54 52 66Z'));
  c.fillStyle = white;
  c.fill(new Path2D('M46.5 38a5.5 5.5 0 0 1 11 0a5.5 5.5 0 0 1-11 0Z'));
  label('Pin City', 80, 56, 31, white, 760, -1.4);
  label('#' + number, 557, 55, 24, dim, 630, -0.9, 'right');
  const total = scores.reduce((sum, p) => sum + p, 0);
  const shift = total < 10 ? 76 : total < 100 ? 38 : 0;
  label(String(total), 344 - shift, 178, 119, white, 800, -7, 'right');
  label('/ 500', 364 - shift, 174, 36, dim, 590, -1.6);
  scores.forEach((points, i) => {
    const x = 88 + 106 * i;
    label(String(points), x, 262, 40, white, 715, -1.6, 'center');
    label(miles[i] + ' mi', x, 292, 19, dim, 590, -0.5, 'center');
  });
  box(36, 328, 528, 1, 0, '#ffffff30');
  label(streak + '-day streak', 36, 371, 21, white, 640, -0.65);
  label('Best pin ' + Math.max(...scores), 564, 371, 21, white, 640, -0.65, 'right');
}

export const share = (value: unknown): Shared | undefined =>
  isPinScore(value)
    ? {
        text: scoresText('📍 Pin City', value),
        card: { number: value.number, draw: (canvas) => draw(canvas, value) },
      }
    : undefined;
