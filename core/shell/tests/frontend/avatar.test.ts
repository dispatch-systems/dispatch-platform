import assert from 'node:assert/strict';
import test from 'node:test';
import { initials } from '../../frontend/lib/avatar.js';

test("a person's initials are the first letters of their name's first two words, split on spaces", () => {
  assert.deepEqual(
    ['Mary-Jane Smith', "O'Brien Smith", 'ana maría lópez', 'Mary', '  Mary   Smith ', ''].map(
      initials,
    ),
    ['MS', 'OS', 'AM', 'M', 'MS', '?'],
  );
});
