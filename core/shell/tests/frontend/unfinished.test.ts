import assert from 'node:assert/strict';
import test from 'node:test';
import {
  dropAccountUnfinished,
  keepUnfinished,
  keepUnfinishedFor,
  readUnfinished,
  unfinishedKey,
} from '../../frontend/runtime/unfinished.js';

const HOUR = 60 * 60 * 1000;

/** A browser's storage, which lists what it keeps as its own keys. */
function storage() {
  const methods = {
    getItem: (key: string) => kept[key] ?? null,
    setItem: (key: string, value: string) => void (kept[key] = value),
    removeItem: (key: string) => void delete kept[key],
  };
  const kept = Object.create(methods) as Record<string, string>;
  return kept;
}
/** Goes to `tab` of the browser, a new one unless given. */
function openTab(tab = storage()) {
  Object.assign(globalThis, { sessionStorage: tab });
  return tab;
}
const openBrowser = () => {
  Object.assign(globalThis, { localStorage: storage() });
  return openTab();
};

test('what’s unfinished is only its writer’s, until they sign out in any of the browser’s tabs', (t) => {
  t.mock.timers.enable({ apis: ['Date'], now: Date.parse('2026-11-08T08:00:00Z') });
  const tab = openBrowser();
  // Both act as the same person there, as a platform owner linked to them does.
  const note = () => unfinishedKey('person_a', 'dsp_a', 'note');
  keepUnfinishedFor('user_a');
  keepUnfinished(note(), 'Half written');
  assert.equal(readUnfinished(unfinishedKey('person_a', 'dsp_b', 'note')), undefined);
  keepUnfinishedFor('user_b');
  assert.equal(readUnfinished(note()), undefined);
  keepUnfinished(note(), 'Another');

  openTab();
  dropAccountUnfinished();
  openTab(tab);
  assert.equal(readUnfinished(note()), undefined);
  // Its editor, still open there, keeps none of it again until they're signed in again.
  t.mock.timers.tick(1);
  keepUnfinished(note(), 'Another since');
  assert.equal(readUnfinished(note()), undefined);
  keepUnfinishedFor('user_b');
  keepUnfinished(note(), 'Another since');
  assert.equal(readUnfinished(note()), 'Another since');
  keepUnfinishedFor('user_a');
  assert.equal(readUnfinished(note()), 'Half written');

  dropAccountUnfinished();
  assert.deepEqual(Object.keys(tab), ['dispatch-unfinished:user_b:person_a:dsp_a:note']);
});

test('what’s unfinished leaves the tab a day after it was written, however often it’s opened', (t) => {
  t.mock.timers.enable({ apis: ['Date'], now: Date.parse('2026-11-08T08:00:00Z') });
  const tab = openBrowser();
  keepUnfinishedFor('user_a');
  const key = unfinishedKey('person_a', 'dsp_a', 'note');
  keepUnfinished(key, 'Half written');
  t.mock.timers.tick(23 * HOUR);
  // Its editor, opened with it, keeps it as it was.
  keepUnfinished(key, readUnfinished(key)!);
  t.mock.timers.tick(HOUR);
  assert.equal(readUnfinished(key), undefined);
  assert.deepEqual(Object.keys(tab), []);
});
