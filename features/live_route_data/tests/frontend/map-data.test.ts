import test from 'node:test';
import assert from 'node:assert/strict';
import { frame, fit, origin } from '../../frontend/history/frame.js';
import { compare, at, change } from '../../frontend/history/model.js';
import type { Day, Roof } from '../../api/history.js';

test('zoom and pan stay within the survey and reset to the same extent', () => {
  let seed = 7;
  const random = () => (seed = (seed * 16807) % 2147483647) / 2147483647;
  let view = origin;
  for (let i = 0; i < 500; i++) {
    view = frame(view, random() * 22, (random() - 0.5) * 30, (random() - 0.5) * 30);
    assert(view.zoom >= 1 && view.zoom <= 16);
    for (const offset of [view.x, view.y]) {
      assert(offset - view.zoom / 2 <= -0.5 + 1e-9);
      assert(offset + view.zoom / 2 >= 0.5 - 1e-9);
    }
    const width = 1 + 2 * random(),
      fitted = fit(view, width, 1);
    assert(Math.abs(fitted.x) <= Math.max(0, (view.zoom - width) / 2));
    const reset = frame(view, 1);
    assert(reset.x === 0 && reset.y === 0 && reset.zoom === 1);
  }
});
test('new footprints change the denominator separately from gains and restored matches', () => {
  const days: Day[] = [
    [4, 2, 0, 0, 0],
    [5, 4, 1, 0, 1],
    [5, 3, 0, 1, 0],
  ].map(([n, c, g, l, a], i) => ({
    day: '2026-12-2' + i,
    base: 'example',
    shared: '',
    archive: 1,
    updated: 1,
    cells: 1,
    seconds: 0,
    edition: 'demo',
    written: 1,
    published: '',
    states: { CA: [n!, c!, n!, 0, 0, 0, g!, l!, 0, a!, 0] },
  }));
  const s = compare(days, '', 0, 2);
  assert.deepEqual([s.gained, s.lost, s.added, s.net], [1, 1, 1, 1]);
  assert.equal(s.pp?.toFixed(1), '10.0');
  const roof: Roof = [
    'M0 0',
    1,
    1,
    [
      ['2026-12-20', ['number', '10', '', 'Public map', true]],
      ['2026-12-22', ['direct', '10', '10 Oak', 'Public map', true]],
      ['2026-12-23', null],
    ],
  ];
  const status = (day: string) => at(roof, day)?.[1];
  assert.equal(change(status('2026-12-21'), status('2026-12-22')), 'Gained');
  assert.equal(change(status('2026-12-22'), status('2026-12-23')), 'Removed');
});
