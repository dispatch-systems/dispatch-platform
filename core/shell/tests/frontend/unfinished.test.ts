import assert from 'node:assert/strict';
import test from 'node:test';
import {
  dropOldUnfinished,
  dropUnfinishedOf,
  keepUnfinished,
  readUnfinished,
  unfinishedKey,
} from '../../frontend/runtime/unfinished.js';

const HOUR = 60 * 60 * 1000;

/** A tab's storage, which lists what it keeps as its own keys, as a browser's does. */
function openTab() {
  const methods = {
    getItem: (key: string) => tab[key] ?? null,
    setItem: (key: string, value: string) => void (tab[key] = value),
    removeItem: (key: string) => void delete tab[key],
  };
  const tab = Object.create(methods) as Record<string, string>;
  Object.assign(globalThis, { sessionStorage: tab });
  return tab;
}

test('what’s unfinished is only its writer’s, until they sign out', () => {
  openTab();
  const mine = unfinishedKey('user_a', 'dsp_a', 'note');
  const theirs = unfinishedKey('user_b', 'dsp_a', 'note');
  keepUnfinished(mine, 'Half written');
  assert.equal(readUnfinished(mine), 'Half written');
  assert.equal(readUnfinished(theirs), undefined);
  assert.equal(readUnfinished(unfinishedKey('user_a', 'dsp_b', 'note')), undefined);
  keepUnfinished(theirs, 'Another');
  dropUnfinishedOf('user_a');
  assert.equal(readUnfinished(mine), undefined);
  assert.equal(readUnfinished(theirs), 'Another');
});

test('what’s unfinished leaves the tab a day after it was written, however often it’s opened', (t) => {
  t.mock.timers.enable({ apis: ['Date'], now: Date.parse('2026-11-08T08:00:00Z') });
  const tab = openTab();
  const key = unfinishedKey('user_a', 'dsp_a', 'note');
  keepUnfinished(key, 'Half written');
  t.mock.timers.tick(23 * HOUR);
  dropOldUnfinished();
  // Its editor, opened with it, keeps it as it was.
  keepUnfinished(key, readUnfinished(key)!);
  t.mock.timers.tick(HOUR);
  dropOldUnfinished();
  assert.deepEqual(Object.keys(tab), []);
});
