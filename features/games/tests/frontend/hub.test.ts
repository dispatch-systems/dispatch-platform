import test from 'node:test';
import assert from 'node:assert/strict';
import { heardFromHub, hubAddress } from '../../frontend/hub/messages.js';
import { across, place } from '../../frontend/widgets/today.js';

const HUB = 'https://games.example.test';

test("an address is the hub's only when it is a path of its own", () => {
  assert.equal(hubAddress(HUB, '/'), '/');
  assert.equal(hubAddress(HUB, '/wordy?day=1#board'), '/wordy?day=1#board');
  assert.equal(hubAddress(HUB, '/a/../wordy'), '/wordy');
  for (const other of [
    '//example.test/wordy',
    '/\\example.test',
    '/\t/example.test',
    'https://example.test/',
    'javascript:alert(1)',
    'wordy',
    '',
    `/${'a'.repeat(500)}`,
    null,
    7,
  ])
    assert.equal(hubAddress(HUB, other), undefined, String(other));
});

test('the hub is heard only from its own frame and address, and only what it may say', () => {
  const frame = {} as Window;
  const heard = (data: unknown, source = frame, origin = HUB) =>
    heardFromHub({ data, source, origin }, frame, HUB);
  assert.deepEqual(heard({ dispatchGames: 1, ready: true }), { kind: 'ready' });
  assert.deepEqual(heard({ dispatchGames: 1, ticket: true }), { kind: 'ticket' });
  assert.deepEqual(heard({ dispatchGames: 1, at: '/wordy', playing: true }), {
    kind: 'at',
    at: '/wordy',
    playing: true,
  });
  const step = { dispatchGames: 1, to: '/boards' };
  assert.deepEqual(heard(step), { kind: 'step', to: '/boards', back: false });
  assert.deepEqual(heard({ ...step, back: true }), { kind: 'step', to: '/boards', back: true });
  assert.deepEqual(heard({ dispatchGames: 1, at: '/' }), { kind: 'at', at: '/', playing: false });
  for (const said of [
    { ready: true },
    { dispatchGames: 2, ready: true },
    { dispatchGames: 1 },
    { dispatchGames: 1, at: '//example.test' },
    { dispatchGames: 1, to: '//example.test' },
    { dispatchGames: 1, ticket: 'mine' },
    null,
    'ready',
  ])
    assert.equal(heard(said), undefined);
  assert.equal(heard({ dispatchGames: 1, ready: true }, {} as Window), undefined);
  assert.equal(heard({ dispatchGames: 1, ready: true }, frame, 'https://example.test'), undefined);
  assert.equal(
    heardFromHub(
      { data: { dispatchGames: 1, ready: true }, source: null, origin: HUB },
      undefined,
      HUB,
    ),
    undefined,
  );
});

test("the widget's rings go in full lines, and its place reads as people say it", () => {
  assert.deepEqual(
    [
      [3, 2],
      [2, 2],
      [1, 3],
      [2, 1],
      [4, 4],
    ].map(([columns, rows]) => across(6, columns!, rows!)),
    [6, 3, 2, 6, 3],
  );
  assert.equal(across(1, 4, 4), 1);
  assert.deepEqual([1, 2, 3, 4, 11, 12, 13, 21, 102, 111].map(place), [
    '1st',
    '2nd',
    '3rd',
    '4th',
    '11th',
    '12th',
    '13th',
    '21st',
    '102nd',
    '111th',
  ]);
});
