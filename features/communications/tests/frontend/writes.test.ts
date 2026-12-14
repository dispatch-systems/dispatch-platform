import assert from 'node:assert/strict';
import test from 'node:test';
import { begins } from '../../../../core/shell/frontend/runtime/data-policy.js';
import { lineWrites } from '../../frontend/writes.js';

test('a line’s writes read again its own reads: none for who is typing, how many wait alone for an answer, and no opinion on another’s', () => {
  const base = '/api/dsp/hr-line';
  const write = lineWrites((path) => begins(path, base))!;
  const reads = [`${base}/waiting`, `${base}/phones`, `${base}/push`];
  for (const read of [...reads, '/api/dsp/timecards', '/api/dsp/communications/waiting'])
    assert.equal(write(`${base}/conversations/C1/typing`, read), false, read);
  for (const answer of [
    `${base}/conversations/C1/messages`,
    `${base}/conversations/C1/messages/M1/retry`,
    `${base}/conversations/C1/done`,
  ])
    assert.deepEqual(
      [...reads, '/api/dsp/timecards'].map((read) => write(answer, read)),
      [true, false, false, false],
      answer,
    );
  for (const read of reads) assert.equal(write(`${base}/phones/P1/rename`, read), true, read);
  assert.equal(write(`${base}/phones/P1/rename`, '/api/dsp/timecards'), false);
  // Another owner's write is another's to say.
  assert.equal(write('/api/dsp/communications/conversations/C1/typing', reads[0]!), undefined);
  assert.equal(write('/api/dsp/timecards/sync', reads[0]!), undefined);
});
