import assert from 'node:assert/strict';
import test from 'node:test';
import {
  inspectionBand,
  inspectionClock,
  inspectionDuration,
  inspectionDate,
  inspectionWeekday,
  inspectionShortfall,
  shortDrivers,
  weekDays,
  weekStart,
} from '../../frontend/dvic.js';
import { chosenView, linkedDay, type DvicChoice } from '../../frontend/chosen-view.js';
import type { DvicInspection } from '../../api/index.js';
import { mutationAffects } from '../../../../core/shell/frontend/runtime/data-policy.js';
import { installFeatures } from '../../../../core/shell/frontend/runtime/slots.js';
import { feature } from '../../frontend/feature.js';

// DVIC's cache rules come from its manifest.
installFeatures([feature]);

const row = (id: string, fleetType = 'CV'): DvicInspection => ({
  id,
  startDate: '2026-09-26',
  driverId: 'driver-1',
  driverName: 'Taylor Brooks',
  vin: '1FIXTURE000000001',
  fleetType,
  inspectionType: 'PRE_TRIP_DVIC',
  status: 'PASSED',
  startTime: '2026-09-26 23:59:01',
  endTime: '2026-09-27 00:00:15',
  durationSeconds: 74,
  minimumSeconds: 90,
  shortBySeconds: 16,
  sourceReportDate: '2026-09-27',
});

test('inspection weeks use Sunday dates across year and DST boundaries; source clocks never shift', () => {
  assert.equal(weekStart('2026-09-26'), '2026-09-20');
  assert.equal(weekStart('2027-01-01'), '2026-12-27');
  assert.equal(weekDays('2026-03-08').at(-1), '2026-03-14');
  assert.equal(inspectionDate('2026-09-26'), 'Sep 26');
  assert.equal(inspectionDate('2026-09-26', true), 'Sat, Sep 26');
  assert.equal(inspectionWeekday('2026-09-26'), 'Sat');
  assert.equal(inspectionClock('2026-09-26 23:59:01'), '11:59:01 PM');
  assert.equal(inspectionClock('2026-09-27T00:00:15'), '12:00:15 AM');
  assert.equal(inspectionDuration(89.9999), '1m 29s');
  assert.equal(inspectionDuration(69.7), '1m 9s');
  assert.equal(inspectionDuration(0.0001), '<1s');
  assert.equal(inspectionDuration(0), '0s');
  assert.equal(inspectionDuration(300), '5m');
  assert.equal(inspectionShortfall(0.0001), '1s');
  assert.equal(inspectionShortfall(90 - 69.7), '21s');
  assert.equal(inspectionShortfall(56), '56s');
  assert.equal(inspectionShortfall(20.000000000000004), '20s');
  assert.equal(inspectionDuration(19.999999999999996), '20s');
  assert.equal(inspectionShortfall(0), '0s');
});

test('a linked day wins over the week, day, tab and filters DVIC was left on; a day it cannot show does not', () => {
  const kept: DvicChoice = {
    tab: 'week',
    week: '2026-09-06',
    day: '2026-09-08',
    query: 'Taylor',
    vehicles: 'dot',
    page: 2,
  };
  const chosen = (query: string) => {
    const linked = linkedDay(new URLSearchParams(query));
    const {
      start,
      day,
      tab,
      query: words,
      vehicles,
      page,
    } = chosenView(linked, kept, undefined, '2026-09-30');
    return [start, day, tab, words, vehicles, page];
  };
  assert.deepEqual(chosen('day=2026-09-23'), ['2026-09-20', '2026-09-23', 'day', '', '', 0]);
  const left = ['2026-09-06', '2026-09-08', 'week', 'Taylor', 'dot', 2];
  assert.deepEqual(chosen(''), left);
  assert.deepEqual(chosen('day=2026-02-30'), left);
});
test('DVIC mutations refresh DVIC without invalidating timecard data', () => {
  assert.equal(mutationAffects('/api/dsp/dvic/collect', '/api/dsp/dvic/status'), true);
  assert.equal(mutationAffects('/api/dsp/dvic/collect', '/api/dsp/timecards'), false);
});

test('bands follow the share of the minimum with exact boundaries', () => {
  const at = (durationSeconds: number, minimumSeconds: 90 | 300 = 90) => ({
    ...row('x'),
    durationSeconds,
    minimumSeconds,
    shortBySeconds: minimumSeconds - durationSeconds,
  });
  assert.equal(inspectionBand(at(67.5)), 'high');
  assert.equal(inspectionBand(at(67.499)), 'mid');
  assert.equal(inspectionBand(at(31.5)), 'mid');
  assert.equal(inspectionBand(at(31.499)), 'low');
  assert.equal(inspectionBand(at(0)), 'low');
  assert.equal(inspectionBand(at(225, 300)), 'high');
  assert.equal(inspectionBand(at(104, 300)), 'low');
});

test('Latest DVIC names each driver once, at their shortest, shortest first, with how many they had', () => {
  const short = (id: string, driverId: string, durationSeconds: number) => ({
    ...row(id),
    driverId,
    durationSeconds,
  });
  // The day's read orders them shortest first.
  const drivers = shortDrivers([
    short('a', 'driver-2', 20),
    short('b', 'driver-1', 40),
    short('c', 'driver-2', 60),
    short('d', 'driver-3', 80),
  ]);
  assert.deepEqual(
    drivers.map(({ shortest, count }) => [shortest.id, count]),
    [
      ['a', 2],
      ['b', 1],
      ['d', 1],
    ],
  );
});
