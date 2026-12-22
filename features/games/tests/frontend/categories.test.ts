import assert from 'node:assert/strict';
import test from 'node:test';
import { shuffled, tileText } from '../../frontend/frames/categories/board.js';
import { validateShare } from '../../frontend/game/calls.js';

test('shuffling preserves every original tile identity and leaves the saved order alone', () => {
  const original = Array.from({ length: 16 }, (_, i) => i);
  let order = original;
  for (let i = 0; i < 100; i++) {
    const before = [...order];
    const mixed = shuffled(order);
    assert.deepEqual(order, before);
    assert.deepEqual(
      [...mixed].sort((a, b) => a - b),
      original,
    );
    order = mixed;
  }
});

test('a long word may break between its syllables, and never beside its first or last letters', () => {
  const broken = (text: string) => tileText(text).replaceAll('\u00ad', '-');
  assert.equal(broken('CONGRATULATIONS'), 'CON-GRA-TU-LA-TIONS');
  assert.equal(broken('BACKGAMMON SET'), 'BACK-GAM-MON SET');
  assert.equal(broken('ELEPHANTS'), 'ELE-PHANTS');
  assert.equal(broken('CROSSING'), 'CROSSING');
});

test('share accepts only bounded Categories color traces', () => {
  const score = {
    number: 3,
    streak: 1,
    points: 100,
    solved: 4,
    contrast: false,
    history: [0, 1, 2, 3].map((i) => [i, i, i, i]),
  };
  const validate = (value: unknown) => validateShare('categories', value);
  assert.deepEqual(validate(score), { game: 'categories', score });
  assert.equal(validate('answer'), undefined);
  assert.equal(validate({ ...score, history: [...score.history, [0, 1, 2, 'answer']] }), undefined);
  assert.equal(validate({ ...score, history: score.history.concat(score.history) }), undefined);
});

test('the game determines the share renderer even with fields from another game', () => {
  const score = { number: 3, streak: 1, scores: [60, 70, 80, 90, 100], history: null };
  assert.deepEqual(validateShare('huey', score), { game: 'huey', score });
  assert.equal(validateShare('huey', 'answer'), undefined);
  assert.equal(validateShare('categories', score), undefined);
  assert.equal(validateShare('wordy', 'result'), 'result');
  assert.equal(validateShare('vault', 'result'), 'result');
  assert.equal(validateShare('vault', score), undefined);
});
