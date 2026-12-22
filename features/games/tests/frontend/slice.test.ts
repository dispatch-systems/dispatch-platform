import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { across, cut, score, type Line, type Point } from '../../frontend/frames/slice/cut.js';
import { validateShare } from '../../frontend/game/calls.js';

type Case = { name: string; shape: string; line: Line; goal: number; points: number | null };
const { shapes, cuts } = JSON.parse(
  readFileSync('features/games/tests/fixtures/slice-cuts.json', 'utf8'),
) as { shapes: Record<string, Point[]>; cuts: Case[] };

// `tests/backend/slice.rs` holds the server to the same answers.
test('the page scores a cut as the server does', () => {
  for (const { name, shape, line, goal, points } of cuts) {
    const pieces = cut(shapes[shape]!, line);
    assert.equal(pieces ? score(pieces[0].share, goal) : null, points, name);
  }
});

test('a line drawn anywhere, either way, makes the same two pieces once it runs across the board', () => {
  const place = (): Point => [Math.random() * 4000, Math.random() * 4000];
  let made = 0;
  for (let i = 0; i < 2000; i++) {
    const shape = shapes[i % 2 ? 'u' : 'square']!;
    const drawn: Line = [place(), place()];
    if (Math.hypot(drawn[1][0] - drawn[0][0], drawn[1][1] - drawn[0][1]) < 300) continue;
    const line = across(drawn);
    assert.ok(line.flat().every((k) => Number.isInteger(k) && k >= -2000 && k <= 6000));
    const pieces = cut(shape, line);
    const turned = cut(shape, [line[1], line[0]]);
    const loose = cut(shape, drawn);
    if (!pieces || !turned || !loose) continue;
    made++;
    assert.ok(pieces[0].share <= pieces[1].share);
    assert.ok(Math.abs(pieces[0].share + pieces[1].share - 100) < 1e-9);
    assert.ok(Math.abs(pieces[0].share - turned[0].share) < 1e-9);
    // Whole numbers move a line by less than anyone can see.
    assert.ok(Math.abs(pieces[0].share - loose[0].share) < 0.1);
  }
  assert.ok(made > 1000);
});

test("share accepts Slice's five scores with what each cut took off", () => {
  const score = { number: 3, streak: 1, scores: [100, 92, 0, 40, 60], shares: [50, 49, 1, 20, 25] };
  const validate = (value: unknown) => validateShare('slice', value);
  assert.deepEqual(validate(score), { game: 'slice', score });
  assert.equal(validate({ ...score, shares: undefined }), undefined);
  assert.equal(validate({ ...score, shares: [50, 49, 1, 20] }), undefined);
  assert.equal(validate({ ...score, shares: [50, 49, 1, 20, 51] }), undefined);
  assert.equal(validate({ ...score, shares: [50, 49, 1, 20, NaN] }), undefined);
});
