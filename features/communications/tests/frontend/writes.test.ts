import assert from 'node:assert/strict';
import test from 'node:test';
import { lineTexting } from '../../api/client.js';
import { DISPATCH_PHONE } from '../../frontend/line.js';
import { lineSlots } from '../../frontend/lines.js';

test('another feature’s line reads again its own reads as it writes: none for who is typing, how many wait alone for an answer or a name changed in Driver Match, and no opinion on another’s', () => {
  const base = '/api/dsp/front-desk';
  const { write } = lineSlots({
    ...DISPATCH_PHONE,
    id: 'front_desk',
    name: 'Front Desk',
    page: 'front-desk',
    texting: lineTexting(base),
  }).cache;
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
  // Whom those waiting are with, as Driver Match names them.
  assert.deepEqual(
    reads.map((read) => write('/api/dsp/driver-match/merge', read)),
    [true, false, false],
  );
  // Another owner's write is another's to say.
  assert.equal(write('/api/dsp/communications/conversations/C1/typing', reads[0]!), undefined);
  assert.equal(write('/api/dsp/timecards/sync', reads[0]!), undefined);
});
