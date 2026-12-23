import test from 'node:test';
import assert from 'node:assert/strict';
import { parseApiResponse } from '../../../../core/shell/frontend/runtime/replies.js';
import { mutationAffects } from '../../../../core/shell/frontend/runtime/data-policy.js';
import { installFeatures } from '../../../../core/shell/frontend/runtime/slots.js';
import { feature } from '../../frontend/feature.js';
import type { WordyGuess } from '../../api/generated/WordyGuess.js';
import { letterMarks, typing } from '../../frontend/frames/wordy/board.js';

const guess = (word: string, marks: WordyGuess['marks']): WordyGuess => ({ word, marks });

test('a key shows the most any guess has told of its letter', () => {
  const hello = guess('hello', ['absent', 'elsewhere', 'elsewhere', 'absent', 'absent']);
  assert.equal(letterMarks({ guesses: [hello] }).get('l'), 'elsewhere');
  const known = letterMarks({
    guesses: [
      // `e` is elsewhere here and in its place below; the first `l` is elsewhere, the second
      // not in the word, in one guess.
      hello,
      guess('slate', ['absent', 'right', 'absent', 'absent', 'right']),
      hello,
    ],
  });
  assert.equal(known.get('e'), 'right');
  assert.equal(known.get('l'), 'right');
  assert.equal(known.get('h'), 'absent');
  assert.equal(known.get('q'), undefined);
});

test('typing fills five letters and no more, and takes the last one back', () => {
  let typed = '';
  for (const key of ['C', 'r', '1', 'a', 'Shift', 'n', 'e', 's']) typed = typing(typed, key);
  assert.equal(typed, 'crane');
  assert.equal(typing(typed, 'Backspace'), 'cran');
  assert.equal(typing('', 'Backspace'), '');
});

test('a Wordy guess changes its boards and how far the library says its day has gone, and nothing else', () => {
  installFeatures([feature]);
  const guess = '/api/dsp/games/wordy/guess';
  assert.equal(mutationAffects(guess, '/api/dsp/games/wordy/today'), true);
  assert.equal(mutationAffects(guess, '/api/dsp/games/wordy/leaderboard?period=today'), true);
  assert.equal(mutationAffects(guess, '/api/dsp/games/vault/stats'), false);
  assert.equal(mutationAffects(guess, '/api/dsp/games'), true);
  assert.equal(mutationAffects(guess, '/api/dsp/timecards'), false);
  const introduced = '/api/dsp/games/introduced';
  assert.equal(mutationAffects(introduced, '/api/dsp/games'), true);
  assert.equal(mutationAffects(introduced, '/api/dsp/games/wordy/today'), false);
});

test('a board must have a real date and a mark for every letter', async () => {
  installFeatures([feature]);
  const board = {
    day: '2028-02-29',
    number: 12,
    resetsAt: Date.parse('2028-03-01T08:00:00Z'),
    result: { points: 6, rank: 1, streak: 1 },
    limit: 6,
    guesses: [guess('crane', ['right', 'right', 'right', 'right', 'right'])],
    outcome: 'solved',
    answer: 'crane',
  };
  const read = (value: unknown) => parseApiResponse('/api/dsp/games/wordy/today', 'GET', value);
  assert.deepEqual(await read(board), board);
  for (const day of ['2027-02-29', '2028-13-01', '2028-2-1'])
    await assert.rejects(read({ ...board, day }), /invalid_api_response/);
  await assert.rejects(
    read({ ...board, guesses: [guess('crane', ['right'])] }),
    /invalid_api_response/,
  );
});
