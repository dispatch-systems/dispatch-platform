import test from 'node:test';
import assert from 'node:assert/strict';
import { frame, grid, lngLat, project, viewport, cell } from '../../frontend/history/frame.js';
import { compare, at, change } from '../../frontend/history/model.js';
import type { Day, Roof } from '../../api/history.js';

test('zoom preserves the geographic center and bounds survey reads across tile edges', () => {
  let seed = 7;
  const random = () => (seed = (seed * 16807) % 2147483647) / 2147483647;
  for (let i = 0; i < 500; i++) {
    const lon = -165 + 100 * random(),
      lat = 20 + 47 * random();
    const zoom = 1 + 19 * random();
    const width = 320 + random() * 3500,
      height = 300 + random() * 1700;
    const v = frame(lon, lat, zoom, width, height);
    const center = grid(lon, lat);
    const [x, y] = project(v, center);
    assert(Math.abs(x - width / 2) < 1e-6 && Math.abs(y - height / 2) < 1e-6);
    const [lng, latitude] = lngLat(...center);
    assert(Math.abs(lng - lon) < 1e-9 && Math.abs(latitude - lat) < 1e-9);
    const { layer, query } = viewport(v);
    const q = new URLSearchParams(query);
    if (layer === 'areas' || layer === 'buildings') {
      const w = Number(q.get('width')),
        h = Number(q.get('height'));
      assert(w <= 64 && h <= 64);
      if (layer === 'buildings') assert(w * h <= 12);
      const left = Number(q.get('x')),
        top = Number(q.get('y'));
      assert(left === Math.floor(v.left) && top === Math.floor(v.top));
      assert(left + w > v.left + width / v.scale && top + h > v.top + height / v.scale);
    }
  }
  const id = 2764 * 16384 + 6530;
  assert.deepEqual(cell(id), [2764.5, 6530.5]);
  const v = frame(...lngLat(...cell(id, 4095)), 17, 800, 500);
  assert.deepEqual(viewport(v), { layer: 'buildings', query: 'x=2764&y=6530&width=2&height=1' });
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
