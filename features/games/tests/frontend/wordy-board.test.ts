import test from 'node:test';
import assert from 'node:assert/strict';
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
