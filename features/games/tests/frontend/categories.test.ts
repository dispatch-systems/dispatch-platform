import assert from 'node:assert/strict';
import test from 'node:test';
import { shuffled, tileText } from '../../frontend/frames/categories/board.js';
import { share } from '../../frontend/frames/categories/share.js';
import { sharedBy } from '../../frontend/game/about.js';
import { share as shareHuey } from '../../frontend/frames/huey/share.js';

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
  assert.equal(share(score)?.card?.number, 3);
  assert.equal(share('answer'), undefined);
  assert.equal(share({ ...score, history: [...score.history, [0, 1, 2, 'answer']] }), undefined);
  assert.equal(share({ ...score, history: score.history.concat(score.history) }), undefined);
});

test("a game's share takes none of another's scores", () => {
  const score = { number: 3, streak: 1, scores: [60, 70, 80, 90, 100], history: null };
  assert.match(shareHuey(score)!.text, /Huey #3 .* 400\/500/);
  assert.equal(shareHuey('answer'), undefined);
  assert.equal(share(score), undefined);
  // One that makes no card shares its text, and nothing else.
  assert.deepEqual(sharedBy({}, 'result'), { text: 'result' });
  assert.equal(sharedBy({}, score), undefined);
  assert.equal(sharedBy({ share }, 'result'), undefined);
});
