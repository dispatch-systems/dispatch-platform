import assert from 'node:assert/strict';
import test from 'node:test';
import type { LiveMapRoute } from '../../api/index.js';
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
