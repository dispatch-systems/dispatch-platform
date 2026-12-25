import test from 'node:test';
import assert from 'node:assert/strict';
import type { MailMessage, PlatformDiagnostics, PlatformHealth } from '../../api/index.js';
import { parseApiResponse } from '../../../shell/frontend/runtime/replies.js';
import { issues } from '../../frontend/diagnostics/attention.js';
import type { CollectionSource } from '../../frontend/diagnostics/collection-history.js';
import { stage } from '../../frontend/diagnostics/mail.js';

const health = (canStart: boolean, failed: number) =>
  ({
    browsers: {
      memory: { canStart, availableBytes: 900 * 1024 ** 2, requiredBytes: 1536 * 1024 ** 2 },
    },
    mail: { failed },
  }) as PlatformHealth;
const diagnostics = (storageAvailableBytes: number): PlatformDiagnostics => ({
  enabled: true,
  storageAvailableBytes,
  runtime: {
    name: '',
    memoryBytes: 0,
    coreMemoryBytes: 0,
    workerMemoryBytes: 0,
    browsers: 0,
  },
  dsps: [],
});

test('Diagnostics validates reads and fixture replies, including large byte counts and DSP records', async () => {
  const empty = diagnostics(0);
  const populated: PlatformDiagnostics = {
    enabled: false,
    storageAvailableBytes: 2 ** 63,
    runtime: {
      name: 'Shared platform (Rust)',
      memoryBytes: 2 ** 63,
      coreMemoryBytes: 2 ** 62,
      workerMemoryBytes: 2 ** 62,
      browsers: 1,
    },
    dsps: (['provisioning', 'active', 'suspended', 'failed'] as const).map((status, index) => ({
      id: `dsp_${index}`,
      name: `Test DSP ${index}`,
      status,
    })),
  };
  for (const method of ['GET', 'POST'] as const) {
    const parse = (value: unknown) => parseApiResponse('/api/platform/diagnostics', method, value);
    for (const value of [empty, populated]) assert.deepEqual(await parse(value), value);
    for (const value of [
      { ...populated, storageAvailableBytes: null },
      { ...populated, runtime: { ...populated.runtime, coreMemoryBytes: undefined } },
      { ...populated, runtime: { ...populated.runtime, workerMemoryBytes: '0' } },
      { ...populated, runtime: { ...populated.runtime, memoryBytes: -1 } },
      { ...populated, runtime: { ...populated.runtime, browsers: 0.5 } },
      { ...populated, dsps: [{ id: null, name: 'Test DSP', status: 'active' }] },
      { ...populated, dsps: [{ id: 'dsp_test', name: 'Test DSP', status: 'unknown' }] },
      { ...populated, storageAvailableBytes: 1e-16 },
    ])
      await assert.rejects(parse(value), { message: 'invalid_api_response' });
  }
});

test('a healthy platform needs no attention; memory, storage and failed mail each raise one issue', () => {
  assert.deepEqual(issues(health(true, 0), diagnostics(15 * 1024 ** 3), [], []), []);
  const found = issues(health(false, 2), diagnostics(14.5 * 1024 ** 3), [], []);
  assert.deepEqual(
    found.map((issue) => issue.id),
    ['browser-memory', 'storage', 'email'],
  );
  assert.match(found[0]!.details[0]!, /900 MiB free, 1536 MiB needed/);
  assert.equal(found[1]!.details[0], 'Only 14.5 GiB of storage is available');
  assert.deepEqual(found[2]!.open, { tab: 'email' });
  assert.equal(found[2]!.details[0], '2 failed deliveries');
});

test('a collection that failed last opens its failure, not a run cancelled since', () => {
  const run = (status: 'failed' | 'cancelled') => ({ job: { id: status, status } });
  const source = {
    key: 'one:paycom.collect',
    warnings: ['Last collection failed'],
    runs: [run('cancelled'), run('failed')],
    outcome: run('failed'),
  } as CollectionSource;
  const [issue] = issues(health(true, 0), diagnostics(15 * 1024 ** 3), [source], []);
  assert.equal(issue!.tone, 'failed');
  assert.deepEqual(issue!.open, { tab: 'collections', source: source.key, run: 'failed' });
});

test('what is broken is one issue for each DSP, but a collection, which its runs say', () => {
  const trouble = (dspId: string | null, name: string, words: string, collection = false) => ({
    id: `${dspId}:${words}`,
    dspId,
    name,
    words,
    collection,
    beganAt: '2026-09-20T00:00:00Z',
  });
  const found = issues(
    health(true, 0),
    diagnostics(15 * 1024 ** 3),
    [],
    [
      trouble(null, 'Dispatch', '1 server error in the last hour'),
      trouble('one', 'Northline Logistics', 'DVIC failed', true),
      trouble('one', 'Northline Logistics', 'Paycom error'),
      trouble('one', 'Northline Logistics', 'Live routes failing'),
    ],
  );
  assert.deepEqual(
    found.map(({ title, details, tone }) => [title, details, tone]),
    [
      ['Dispatch', ['1 server error in the last hour'], 'failed'],
      ['Northline Logistics', ['Paycom error', 'Live routes failing'], 'failed'],
    ],
  );
});

test('an email is undelivered, waiting on the person, or done', () => {
  const message = (fields: Partial<MailMessage>) =>
    ({ status: 'sent', kind: 'invitation', owner: false, ...fields }) as MailMessage;
  assert.equal(stage(message({ status: 'failed' })), 'undelivered');
  assert.equal(stage(message({ status: 'pending' })), 'undelivered');
  assert.equal(stage(message({ kind: 'reset' })), 'done');
  assert.equal(stage(message({ acceptedAt: null })), 'waiting');
  assert.equal(stage(message({ acceptedAt: '2026-09-20T00:00:00Z' })), 'done');
  const owner = { owner: true, acceptedAt: '2026-09-20T00:00:00Z' };
  assert.equal(stage(message({ ...owner, setupComplete: false })), 'waiting');
  assert.equal(stage(message({ ...owner, setupComplete: true })), 'done');
});
