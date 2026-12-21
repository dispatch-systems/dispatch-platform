import assert from 'node:assert/strict';
import test from 'node:test';
import { shuffled } from '../../frontend/frames/categories/board.js';
import { isCategoryScore } from '../../frontend/game/calls.js';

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

test('share accepts only bounded Categories color traces', () => {
  const score = {
    number: 3,
    streak: 1,
    points: 100,
    solved: 4,
    contrast: false,
    history: [0, 1, 2, 3].map((i) => [i, i, i, i]),
  };
  assert.ok(isCategoryScore(score));
  assert.equal(
    isCategoryScore({ ...score, history: [...score.history, [0, 1, 2, 'answer']] }),
    false,
  );
  assert.equal(isCategoryScore({ ...score, history: score.history.concat(score.history) }), false);
});
