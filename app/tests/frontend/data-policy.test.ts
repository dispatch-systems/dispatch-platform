import test from 'node:test';
import assert from 'node:assert/strict';
import '../support/manifests.js';
import {
  collectionAffects,
  mutationAffects,
  type CollectionChange,
} from '../../../core/shell/frontend/runtime/data-policy.js';
import { settingsRead } from '../../../core/shell/frontend/runtime/slots.js';

test('a driver checkpoint touches its employee and days, not another driver, roster, or feature', () => {
  const changes: CollectionChange[] = [
    { provider: 'paycom', dates: ['2026-09-22'], employeeCode: 'A', roster: false },
  ];
  for (const url of [
    '/api/dsp/employees/A?from=2026-09-20',
    '/api/dsp/timecards?date=2026-09-22',
    '/api/dsp/paycom/meal-breaks?date=2026-09-22',
    '/api/dsp/jobs/meal-breaks?date=2026-09-22',
    '/api/dsp/paycom/meal-breaks/period?date=2026-09-22&source=paycom%3AA',
  ])
    assert.equal(collectionAffects(url, changes), true, url);
  // The period's gaps read who Paycom lists, never its days: only a roster or Cortex moves them.
  const gaps = '/api/dsp/paycom/meal-breaks/period-gaps?date=2026-09-22';
  assert.equal(collectionAffects(gaps, [{ ...changes[0]!, roster: true }]), true);
  assert.equal(collectionAffects(gaps, [{ ...changes[0]!, provider: 'cortex' }]), true);
  for (const url of [
    gaps,
    '/api/dsp/employees/B',
    '/api/dsp/employees?limit=100',
    '/api/dsp/timecards?date=2026-09-21',
    '/api/dsp/members',
    '/api/platform/dsps',
  ])
    assert.equal(collectionAffects(url, changes), false, url);
  assert.equal(
    collectionAffects('/api/dsp/employees?limit=100', [{ ...changes[0]!, roster: true }]),
    true,
  );
  assert.equal(
    collectionAffects('/api/dsp/timecards?date=2026-09-22', [
      { ...changes[0]!, provider: 'cortex' },
    ]),
    false,
  );
});

test('writes invalidate their dependencies without flushing unrelated features', () => {
  assert.equal(mutationAffects('/api/dsp/settings/timecard.roster', '/api/dsp/employees/A'), true);
  // A schedule saved on Collectors, or switched, changes the collections alone, and a preview of
  // one nothing; Collect now starts a run, which each read of jobs shows.
  const collectors = '/api/dsp/collectors';
  assert.equal(mutationAffects('/api/dsp/collectors/associates/schedule', collectors), true);
  assert.equal(mutationAffects('/api/dsp/collectors/associates/enabled', collectors), true);
  assert.equal(mutationAffects('/api/dsp/collectors/associates/schedule', '/api/dsp/jobs'), false);
  assert.equal(mutationAffects('/api/dsp/collectors/associates/preview', collectors), false);
  assert.equal(mutationAffects('/api/dsp/collectors/paycom/collect', collectors), true);
  assert.equal(mutationAffects('/api/dsp/collectors/paycom/collect', '/api/dsp/jobs'), true);
  assert.equal(mutationAffects('/api/dsp/uniforms/stock/A', '/api/dsp/employees/A'), false);
  // A Driver Match decision moves drivers between meal-break rows, and nothing else.
  assert.equal(
    mutationAffects('/api/dsp/driver-match/merge', '/api/dsp/paycom/meal-breaks?date=2026-09-22'),
    true,
  );
  assert.equal(
    mutationAffects('/api/dsp/driver-match/apart', '/api/dsp/driver-match/people/K7M2QX'),
    true,
  );
  assert.equal(mutationAffects('/api/dsp/driver-match/split', '/api/dsp/timecards'), false);
  // A finished collection can bring new drivers to match.
  assert.equal(
    collectionAffects('/api/dsp/driver-match', [
      { provider: 'cortex', dates: ['2026-09-22'], employeeCode: null, roster: false },
    ]),
    true,
  );
  assert.equal(mutationAffects('/api/dsp/employees/A/sync', '/api/dsp/employees/A'), true);
  assert.equal(mutationAffects('/api/dsp/employees/A/sync', '/api/dsp/employees/B'), false);
  assert.equal(mutationAffects('/api/session/dsp', '/api/platform/dsps'), false);
});

test('roster changes refresh department options without treating each driver as a settings change', () => {
  const change: CollectionChange = {
    provider: 'paycom',
    dates: [],
    employeeCode: null,
    roster: true,
  };
  assert.equal(collectionAffects(settingsRead, [change]), true);
  assert.equal(collectionAffects(settingsRead, [{ ...change, roster: false }]), false);
});

test('answering in Communications reads again how many wait and nothing else; its other writes, every read of its own', () => {
  const base = '/api/dsp/communications';
  const kept = [`${base}/quick-replies`, `${base}/texts/people`, `${base}/push`, `${base}/phones`];
  for (const answer of [
    `${base}/conversations/C1/messages`,
    `${base}/conversations/C1/messages/M1/retry`,
    `${base}/conversations/C1/done`,
    `${base}/groups/G1/messages`,
    `${base}/groups/G1/done`,
    `${base}/uploads?name=van.jpg&type=image%2Fjpeg`,
    `${base}/texts/uploads?name=van.jpg&type=image%2Fjpeg`,
  ]) {
    assert.equal(mutationAffects(answer, `${base}/waiting`), true, answer);
    for (const read of [...kept, '/api/dsp/timecards?date=2026-09-22'])
      assert.equal(mutationAffects(answer, read), false, `${answer} ${read}`);
  }
  // A contact saved, a group made, the quick replies or a phone changed: each may change any.
  for (const write of [
    `${base}/conversations/C1/contact`,
    `${base}/groups`,
    `${base}/quick-replies`,
    `${base}/phones/P1/rename`,
  ]) {
    for (const read of [...kept, `${base}/waiting`])
      assert.equal(mutationAffects(write, read), true, `${write} ${read}`);
    assert.equal(mutationAffects(write, '/api/dsp/timecards?date=2026-09-22'), false, write);
  }
  // Saying who is typing changes no read, Communications' or another page's.
  for (const read of [...kept, `${base}/waiting`, settingsRead, '/api/dsp/timecards'])
    assert.equal(mutationAffects(`${base}/conversations/C1/typing`, read), false, read);
});

test('an automation saved, made, deleted or tried reads Automations again and no other page', () => {
  const base = '/api/dsp/automations';
  for (const write of [base, `${base}/A1/save`, `${base}/A1/delete`, `${base}/test`]) {
    assert.equal(mutationAffects(write, base), true, write);
    assert.equal(mutationAffects(write, `${base}/A1/runs`), true, write);
    for (const read of [settingsRead, '/api/dsp/communications/waiting', '/api/dsp/timecards'])
      assert.equal(mutationAffects(write, read), false, `${write} ${read}`);
  }
});
