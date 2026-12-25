import test from 'node:test';
import assert from 'node:assert/strict';
import { failureText } from '../../frontend/failures.js';

test('a failure names its provider, and a code nothing words still reads as words', () => {
  assert.equal(failureText('provider_timeout', 'Cortex'), 'Cortex took too long to respond');
  assert.equal(failureText('provider_timeout'), 'The provider took too long to respond');
  // Core words this one for every page.
  assert.equal(
    failureText('connection_busy', 'Cortex'),
    'The browser is busy. Please try again in a moment.',
  );
  assert.equal(failureText('vans_row_invalid', 'Cortex'), 'Vans Row Invalid');
});
