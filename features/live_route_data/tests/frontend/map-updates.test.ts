import assert from 'node:assert/strict';
import test from 'node:test';
import { applyOverview } from '../../api/detail.js';
import { markerWindow } from '../../frontend/map/window.js';
import type { LiveMapRoute, LiveOverview } from '../../api/index.js';
import { demo } from '../../frontend/demo.js';
import { fleetProjector, selectedPoint } from '../../frontend/fleet-points.js';
import { markerDiff, markerProjector } from '../../frontend/map/markers.js';

test('fleet patches change only affected pins, including coincident stops on different routes', () => {
  const { drivers } = demo(1);
  const project = fleetProjector();
  const render = markerProjector();
  const position = { longitude: -117, latitude: 34 };
  const rows: LiveMapRoute[] = drivers.map((d) => ({
    id: d.id,
    assignmentAt: d.assignmentAt,
    stops: [{ id: 'one', number: 1, state: 'left', position, address: 'First', reason: null }],
  }));
  const groups = project(rows, drivers, 'all', '', 'all', []).groups;
  const initial = render('all', [], undefined, undefined, groups);
  const changed = rows[0]!;
  const key = groups.get(changed.id)![0]!.key;
  const replacement = structuredClone(changed);
  const stop = replacement.stops[0]!;
  stop.state = 'completed';
  stop.position = { ...position, latitude: 34.001 };
  const updated = project([replacement, ...rows.slice(1)], drivers, 'all', '', 'all', []).groups;
  const next = render('all', [], undefined, undefined, updated);
  const delta = markerDiff(initial, next)!;
  assert.equal(delta.add.length, 1);
  assert.equal(delta.add[0]!.properties.id, key);
  assert.equal(delta.add[0]!.properties.color, '#687280');
  assert.deepEqual(delta.add[0]!.geometry.coordinates, [-117, 34.001]);
  assert.deepEqual(delta.remove, []);
  const renamed = drivers.map((d) => ({ ...d, name: 'Replacement name' }));
  const fresh = project([replacement, ...rows.slice(1)], renamed, 'all', '', 'all', []).groups;
  assert.deepEqual(markerDiff(next, render('all', [], undefined, undefined, fresh)), {
    add: [],
    remove: [],
  });
  assert.equal(selectedPoint(fresh, key)?.driver.name, 'Replacement name');
  const replaced = [{ ...drivers[0]!, assignmentAt: 2 }, ...drivers.slice(1)];
  const hidden = project(rows, replaced, 'all', '', 'all', []).groups;
  assert.equal(selectedPoint(hidden, key), undefined);
  assert.deepEqual(markerDiff(next, render('all', [], undefined, undefined, hidden)), {
    add: [],
    remove: [key],
  });
  const missing = project(
    [{ ...changed, stops: [{ ...stop, position: null }] }, ...rows.slice(1)],
    drivers,
    'all',
    '',
    'all',
    [],
  ).groups;
  assert.deepEqual(markerDiff(next, render('all', [], undefined, undefined, missing)), {
    add: [],
    remove: [key],
  });
  const duplicate = project(
    [{ ...changed, stops: [stop, stop] }],
    drivers,
    'all',
    '',
    'all',
    [],
  ).groups;
  assert.equal(markerDiff(next, render('all', [], undefined, undefined, duplicate)), undefined);
});

test('the fleet applies only ordered edits to their exact base and keeps other markers intact', () => {
  const d = demo(1).drivers[0]!;
  const row: LiveMapRoute = {
    id: d.id,
    assignmentAt: d.assignmentAt,
    stops: ['a', 'b'].map((id, i) => ({
      id,
      number: i + 1,
      state: 'left',
      address: null,
      reason: null,
      position: { longitude: -116, latitude: 43 },
    })),
  };
  const base: LiveOverview = {
    loaded: 1,
    updatedAt: 1,
    cursor: 'a',
    routes: [row],
    issues: 0,
    packageIssues: 0,
    left: 2,
    completed: 0,
    refreshing: false,
  };
  const change: LiveOverview = {
    ...base,
    base: 'a',
    cursor: 'b',
    left: 1,
    completed: 1,
    routes: [],
    edits: [[d.id, d.assignmentAt, [[1, 'b', 'completed']]]],
  };
  const next = applyOverview(base, change)!;
  assert.equal(next.routes![0]!.stops[1]!.state, 'completed');
  assert.equal(row.stops[1]!.state, 'left');
  const points = fleetProjector();
  const render = markerProjector();
  const draw = (s: LiveOverview) =>
    render('all', [], undefined, undefined, points(s.routes, [d], 'all', '', 'all', []).groups);
  const before = draw(base),
    after = draw(next);
  assert.equal(after.collection().features[0], before.collection().features[0]);
  assert.equal(markerDiff(before, after)?.add.length, 1);
  assert.deepEqual(
    after.collection(),
    draw({ ...next, routes: structuredClone(next.routes) }).collection(),
  );
  const bad: LiveOverview['edits'][] = [
    [[d.id, d.assignmentAt + 1, [[1, 'b', 'completed']]]],
    [[d.id, d.assignmentAt, [[0, 'b', 'completed']]]],
    [
      [
        d.id,
        d.assignmentAt,
        [
          [1, 'b', 'completed'],
          [1, 'b', 'left'],
        ],
      ],
    ],
    [[d.id, d.assignmentAt, [[2, 'c', 'completed']]]],
  ];
  for (const edits of bad) assert.equal(applyOverview(base, { ...change, edits }), undefined);
  assert.equal(applyOverview(base, { ...change, routes: [row] }), undefined);
  assert.equal(applyOverview(next, change), undefined);
});

test('street-level work stays local while fit and the next pan retain every route', () => {
  const { drivers } = demo(1);
  const rows: LiveMapRoute[] = drivers.map((driver, i) => ({
    id: driver.id,
    assignmentAt: driver.assignmentAt,
    stops: Array.from({ length: 150 }, (_, j) => ({
      id: String(j),
      number: j + 1,
      address: null,
      reason: null,
      position: { longitude: -118 + i / 100, latitude: 34 + j / 10000 },
      state: 'left',
    })),
  }));
  const groups = fleetProjector()(rows, drivers, 'all', '', 'all', []).groups;
  const map = markerProjector()('all', [], undefined, undefined, groups);
  const visible = markerWindow();
  const first = visible(map, 15, [
    [-118, 34],
    [-117.995, 34.02],
  ]);
  assert.equal(first.count, 150);
  assert.equal(
    visible(map, 15, [
      [-117.999, 34],
      [-117.994, 34.02],
    ]),
    first,
  );
  const last = visible(map, 16, [
    [-117.27, 34],
    [-117.265, 34.02],
  ]);
  assert.equal(last.count, 150);
  assert.deepEqual(
    last.positions(),
    rows.at(-1)!.stops.map((s) => s.position),
  );
  assert.equal(markerDiff(first, last)?.remove.length, 150);
  assert.equal(map.positions().length, 11100);
  assert.equal(
    visible(map, 13, [
      [-118, 34],
      [-117.995, 34.02],
    ]),
    map,
  );
});
