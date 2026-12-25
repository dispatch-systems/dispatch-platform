import assert from 'node:assert/strict';
import test from 'node:test';
import {
  dropAccountUnfinished,
  dropOldUnfinished,
  keepUnfinished,
  keepUnfinishedFor,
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
  // Both act as the same person there, as a platform owner linked to them does.
  const note = () => unfinishedKey('person_a', 'dsp_a', 'note');
  keepUnfinishedFor('user_a');
  keepUnfinished(note(), 'Half written');
  assert.equal(readUnfinished(unfinishedKey('person_a', 'dsp_b', 'note')), undefined);
  keepUnfinishedFor('user_b');
  assert.equal(readUnfinished(note()), undefined);
  keepUnfinished(note(), 'Another');
  dropAccountUnfinished();
  assert.equal(readUnfinished(note()), undefined);
  keepUnfinishedFor('user_a');
  assert.equal(readUnfinished(note()), 'Half written');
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
