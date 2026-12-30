import assert from 'node:assert/strict';
import test from 'node:test';
import type { WorkDriver } from '../../api/index.js';
import { compare, project, type Plan } from '../../frontend/tabs/work-hours/hours.js';

const nina: WorkDriver = {
  id: 'nina',
  name: 'Nina',
  assignment: 'working',
  shiftStart: 570,
  shiftEnd: 1050,
  days: [630, 605, 0, 650, 635, 630, 0],
  clockIn: null,
  clockOut: null,
  runningSince: null,
  deadline: null,
  issue: null,
};
const schedule: Plan = { group: null, starts: {} };

test('a planned start can change priority, while Paycom takes over both plans and keeps counting locally', () => {
  const group = { ...schedule, group: 585 };
  const custom = { ...group, starts: { nina: 600 } };
  const before = project(nina, schedule, 0);
  assert.equal(before.capacity, 450);
  assert.equal(before.shortfall, 30);
  assert.equal(project(nina, group, 0).shortfall, 15);
  assert.equal(project(nina, custom, 0).shortfall, 0);
  const actual = { ...nina, clockIn: 557, runningSince: 1000, deadline: 1007 };
  const after = project(actual, custom, 1028);
  assert.equal(after.start, 557);
  assert.equal(after.total, 3178);
  assert.equal(after.due, 1007);
  assert.equal(after.shortfall, 43);
  assert.equal(after.planned, false);
  assert.equal(project(actual, custom, 1450).blocked, true);
  const out = project(
    { ...actual, runningSince: null, clockOut: 970, days: [630, 605, 0, 650, 635, 630, 413] },
    custom,
    1600,
  );
  assert.equal(out.remaining, 37);
  assert.equal(out.due, null);
  assert.equal(out.shortfall, 0);
});

test('plans use elapsed minutes through clock changes and deduct work carried in from yesterday', () => {
  const early: WorkDriver = { ...nina, shiftStart: 30, days: [570, 570, 570, 570, 570, 570, 0] };
  assert.equal(project(early, schedule, 0, [[120, 60]]).due, 150);
  assert.equal(project(early, schedule, 0, [[120, 180]]).due, 270);
  assert.equal(project(early, { ...schedule, group: 90 }, 0, [[120, 60]]).due, null);
  assert.equal(project(early, { ...schedule, group: 150 }, 0, [[120, 180]]).due, null);
  const overnight = project({ ...early, days: [570, 570, 570, 570, 570, 570, 120] }, schedule, 0);
  assert.equal(overnight.remaining, 60);
  assert.equal(overnight.due, 90);
});

test('an ambiguous or skipped schedule end needs review without hiding a known cutoff', () => {
  const early: WorkDriver = {
    ...nina,
    shiftStart: 0,
    shiftEnd: 90,
    days: [600, 600, 600, 600, 600, 570, 0],
  };
  const fall = project(early, schedule, 0, [[120, 60]]);
  assert.equal(fall.due, 30);
  assert.equal(fall.shortfall, null);
  assert.equal(fall.rank, 1);
  assert.equal(project({ ...early, shiftEnd: 150 }, schedule, 0, [[120, 180]]).shortfall, null);
  assert.equal(project({ ...early, shiftEnd: 180 }, schedule, 0, [[120, 60]]).shortfall, 210);
  assert.equal(project({ ...early, shiftEnd: 180 }, schedule, 0, [[120, 180]]).shortfall, 90);
});

test('at the limit, projected overages, then the closest remaining drivers, with unknown history held for review', () => {
  const drivers: WorkDriver[] = [
    {
      ...nina,
      id: 'off',
      assignment: 'off',
      shiftStart: null,
      shiftEnd: null,
      days: [600, 600, 600, 600, 600, 560, 0],
    },
    { ...nina, id: 'unknown', issue: 'incomplete', days: [600, 600, 600, 600, 600, null, 0] },
    { ...nina, id: 'limit', days: [600, 600, 600, 600, 600, 600, 0] },
    { ...nina, id: 'safe', shiftEnd: 900 },
    nina,
  ];
  const rows = drivers
    .map((driver) => project(driver, { group: 570, starts: {} }, 0))
    .sort((a, b) => compare(a, b, { key: 'risk', descending: false }));
  assert.deepEqual(
    rows.map((row) => row.driver.id),
    ['limit', 'nina', 'off', 'safe', 'unknown'],
  );
  assert.equal(rows[2]!.start, null);
  assert.equal(rows[4]!.capacity, null);
  assert.equal(rows[4]!.due, null);
});
