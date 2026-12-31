import assert from 'node:assert/strict';
import test from 'node:test';
import { applyDetail, applyOverview, loadStop } from '../../api/detail.js';
import type { LiveOverview } from '../../api/index.js';
import type { LiveDriver, LiveParcel, LiveRoutePatch, LiveStop } from '../../api/index.js';
import { markerProjector } from '../../frontend/map/markers.js';
import {
  deliveryScans,
  distanceFeet,
  formatDistance,
  formatOutcome,
  formatReason,
  issueCode,
  nextStop,
  pace,
  paceGroups,
  paceLabel,
  parseTote,
  sortDrivers,
  stopIssueTags,
  stopLocations,
  stopState,
  valid,
  visibleStops,
} from '../../frontend/model.js';

test('progressive results keep existing routes, clear resolved issues and reject a stale base', () => {
  const one = {
    id: 'first',
    assignmentAt: 1,
    stops: [
      {
        id: 's',
        state: 'issue' as const,
        number: 1,
        position: null,
        address: null,
        reason: 'MISSING',
      },
    ],
  };
  const two = { ...one, id: 'second' };
  const base: LiveOverview = {
    cursor: 'a',
    updatedAt: 1,
    loaded: 1,
    left: 0,
    completed: 0,
    issues: 1,
    packageIssues: 1,
    refreshing: true,
    routes: [one],
  };
  const delta = {
    ...base,
    base: 'a',
    cursor: 'b',
    loaded: 2,
    issues: 2,
    packageIssues: 2,
    routes: [two],
  };
  const full = applyOverview(base, delta);
  assert.deepEqual(full?.routes, [one, two]);
  const carried = applyOverview(full, { ...delta, base: undefined, updatedAt: 2, routes: null });
  assert.equal(carried?.updatedAt, 2);
  assert.equal(carried?.routes, full?.routes);
  const changed = applyOverview(base, { ...delta, updatedAt: 2 });
  assert.deepEqual(changed?.routes, [one, two]);
  assert.equal(
    applyOverview(changed, { ...delta, base: 'b', updatedAt: 3, routes: [] })?.routes,
    changed?.routes,
  );
  const cleared = { ...base, base: 'b', cursor: 'c', loaded: 2, routes: [{ ...one, stops: [] }] };
  assert.deepEqual(applyOverview(full, cleared)?.routes, [...cleared.routes, two]);
  assert.equal(applyOverview(base, cleared), undefined);
  assert.equal(applyOverview({ ...base, updatedAt: 2 }, delta), undefined);
  assert.equal(
    applyOverview(full, { ...cleared, routes: [{ ...one, assignmentAt: 3 }] }),
    undefined,
  );
});

const baseParcel: LiveParcel = {
  id: '1',
  tracking: 'TBA012',
  addressId: null,
  address: null,
  plannedPosition: null,
  driverAid: null,
  tote: null,
  notes: [],
  accessCodes: [],
  animal: false,
  detailsLoaded: true,
  status: 'delivered',
  reason: null,
  startAt: null,
  endAt: null,
  executedAt: null,
  position: null,
  task: null,
};

const driver: LiveDriver = {
  id: 'one',
  name: 'Alex Gray',
  route: null,
  van: null,
  phone: null,
  position: null,
  pace: 'AT_RISK',
  planned: 11,
  assists: [],
  delta: -1,
  completed: 10,
  total: 15,
  packages: 20,
  delivered: 13,
  remaining: 7,
  assignmentAt: 1,
  positionAt: null,
  issues: 0,
  finishAt: null,
};

test('route risk sets the color independently of the signed gap and individual completion', () => {
  const helper = { ...driver, completed: 15, delta: -5 };
  assert.equal(pace(helper), 'risk');
  assert.equal(paceLabel(helper), '5 behind');
  assert.equal(paceLabel({ ...driver, pace: 'COMPLETE', delta: 8 }), 'Complete');
  assert.equal(pace({ ...driver, pace: 'COMPLETE' }), 'done');
  assert.equal(pace({ ...driver, pace: 'BEHIND', delta: -8 }), 'behind');
  assert.equal(pace({ ...driver, delta: -10 }), 'risk');
  assert.equal(pace({ ...driver, pace: 'ON_TIME', delta: 0 }), 'onTime');
  assert.equal(paceLabel({ ...driver, pace: 'ON_TIME', delta: 0 }), 'On time');
  assert.equal(pace({ ...driver, pace: 'AHEAD', delta: 1 }), 'ahead');
  assert.equal(paceLabel({ ...driver, pace: 'AHEAD', delta: 7 }), '7 ahead');
  assert.equal(paceLabel({ ...driver, delta: null }), 'At risk');
  assert.equal(pace({ ...driver, pace: 'NOT_FOUND', delta: 0 }), 'unknown');
  assert.equal(pace({ ...driver, delta: null, pace: null }), 'unknown');
});

test('the map shows the route gap and changes color when Cortex reclassifies the same gap', () => {
  const project = markerProjector();
  const row = {
    ...driver,
    route: 'CX8',
    position: { longitude: -117, latitude: 34 },
    delta: -8,
  };
  const risk = project('drivers', [], [row]).get(row.id)!;
  assert.equal(risk.title, 'Alex Gray · CX8 · 8 behind');
  assert.equal(risk.feature.properties.color, '#fcc201');
  const behind = project('drivers', [], [{ ...row, pace: 'BEHIND' }]).get(row.id)!;
  assert.equal(behind.title, risk.title);
  assert.equal(behind.feature.properties.color, '#ee5a46');
});

test('a shared route counts once and filtering shows the matching pace on every helper', () => {
  const behind = { route: 'CX8', pace: 'BEHIND', delta: -8, planned: null };
  const first = { ...driver, ...behind };
  const helper = { ...driver, id: 'two', route: 'CX9', assists: [behind] };
  const drivers = [first, helper];
  const fleet = paceGroups(drivers, '');
  assert.deepEqual(fleet.visible, drivers);
  assert.deepEqual(
    [...fleet.counts],
    [
      ['behind', 1],
      ['risk', 1],
    ],
  );
  for (const { visible } of [paceGroups(drivers, '', 'behind'), paceGroups(drivers, 'cx8')]) {
    assert.deepEqual(
      visible.map((d) => [d.id, d.route, paceLabel(d), d.planned]),
      [
        ['one', 'CX8', '8 behind', null],
        ['two', 'CX8', '8 behind', null],
      ],
    );
  }
  assert.deepEqual(paceGroups(drivers, 'cx9', 'behind').visible, []);
  assert.deepEqual(paceGroups(drivers, '', 'risk').visible, [helper]);
});

test('No pace counts a confirmed shared route once and unverified drivers separately', () => {
  const shared = { route: 'CX8', pace: 'UNKNOWN', delta: null, planned: null };
  const first = { ...driver, ...shared };
  const helper = { ...driver, id: 'two', route: 'CX9', assists: [shared] };
  const unmatched = { ...first, id: 'three', pace: null };
  const { visible, counts } = paceGroups([first, helper, unmatched], '', 'unknown');
  assert.equal(counts.get('unknown'), 2);
  assert.deepEqual(
    visible.map((d) => d.id),
    ['one', 'two', 'three'],
  );
  assert.ok(visible.every((d) => d.route === 'CX8' && paceLabel(d) === 'No pace'));
});

test('only usable coordinates can place a driver', () => {
  assert.equal(valid(null), false);
  assert.equal(valid({ latitude: 0, longitude: 0 }), false);
  assert.equal(valid({ latitude: 91, longitude: 4 }), false);
  assert.equal(valid({ latitude: 42, longitude: 0 }), true);
});

test('a partially delivered stop stays in Issues and either tracking number finds the whole stop', () => {
  const parcel: LiveParcel = { ...baseParcel };
  const partial: LiveStop = {
    id: 'a',
    number: 7,
    address: null,
    position: null,
    plannedAt: null,
    expectedAt: null,
    packages: [parcel, { ...parcel, id: '2', tracking: 'TBA345', status: 'issue' }],
  };
  const delivered = {
    ...partial,
    id: 'b',
    number: 8,
    packages: [{ ...parcel, id: '3', tracking: null }],
  };
  const left = {
    ...partial,
    id: 'c',
    number: 9,
    packages: [{ ...parcel, id: '4', tracking: null, status: 'left' }],
  };
  const pickup = {
    ...partial,
    id: 'station',
    number: 1,
    packages: [{ ...parcel, id: '5', task: 'PICK_UP', status: 'picked_up' }],
  };
  const stops = [left, pickup, delivered, partial];
  assert.equal(stopState(pickup), 'completed');
  assert.equal(stopState(partial), 'issue');
  assert.equal(nextStop(stops), left);
  assert.equal(nextStop([pickup, delivered, partial]), undefined);
  assert.deepEqual(visibleStops(stops, 'all', ''), [pickup, partial, delivered, left]);
  assert.deepEqual(visibleStops(stops, 'completed', ''), [delivered, pickup]);
  assert.deepEqual(visibleStops(stops, 'left', ''), [left]);
  assert.deepEqual(visibleStops(stops, 'left', 'tba012'), [pickup, partial]);
  for (const query of ['tba345', '#7'])
    assert.deepEqual(visibleStops(stops, 'left', query), [partial]);
});

test('loadout scans on delivery tasks are still Left and never point back to the station', () => {
  const bag = 'NA_HA-DB-3318_GRN';
  const loaded: LiveParcel = {
    ...baseParcel,
    status: 'picked_up',
    task: 'DROP_OFF',
    tote: bag,
    position: { latitude: 34, longitude: -119 },
    executedAt: 1,
  };
  const stop: LiveStop = {
    id: 'a',
    number: 1,
    address: null,
    position: null,
    plannedAt: null,
    expectedAt: null,
    packages: [loaded],
  };
  const mixed = { ...stop, id: 'b', number: 2, packages: [loaded, { ...baseParcel, id: '2' }] };
  assert.deepEqual(visibleStops([stop, mixed], 'completed', ''), []);
  assert.deepEqual(visibleStops([stop, mixed], 'left', ''), [stop, mixed]);
  assert.equal(nextStop([mixed, stop]), stop);
  assert.deepEqual(deliveryScans(stop), []);
  assert.deepEqual(visibleStops([stop], 'all', 'grn 3318'), [stop]);
  assert.deepEqual(visibleStops([stop], 'all', 'green 3318'), [stop]);
  assert.deepEqual(parseTote(bag), { color: '#10b981', label: 'GRN 3318', name: 'Green 3318' });
  assert.deepEqual(parseTote('NA_HA-DB-0071_BLU'), {
    color: '#3b82f6',
    label: 'BLU 0071',
    name: 'Blue 0071',
  });
  assert.deepEqual(parseTote('AR-B-2197-197-YLO'), {
    color: '#eab308',
    label: 'YLO 197',
    name: 'Yellow 197',
  });
  assert.deepEqual(parseTote('AP-O-4019-019-YLO'), {
    color: '#eab308',
    label: 'YLO 019',
    name: 'Yellow 019',
  });
});

test('deliveryScans clusters nearby scan points and flags far or issue scans', () => {
  const planned = { latitude: 43.62, longitude: -116.39 };
  const closeA = { latitude: 43.6201, longitude: -116.39 };
  const closeB = { latitude: 43.620105, longitude: -116.39 };
  const far = { latitude: 43.6205, longitude: -116.39 };
  const base: LiveParcel = {
    ...baseParcel,
    id: 'p1',
    tracking: 'TBA1',
    executedAt: 1,
    position: closeA,
    task: 'Delivery',
  };
  const stop: LiveStop = {
    id: 's1',
    number: 10,
    address: '100 Main St',
    position: planned,
    plannedAt: null,
    expectedAt: null,
    packages: [base, { ...base, id: 'p2', position: closeB }, { ...base, id: 'p3', position: far }],
  };
  const scans = deliveryScans(stop);
  assert.equal(scans.length, 2);
  assert.equal(scans[0]!.far, false);
  assert.equal(scans[1]!.far, true);
  assert.ok(distanceFeet(planned, closeA) > 30 && distanceFeet(planned, closeA) < 45);
  assert.equal(formatDistance(38.4), '38 ft');
  assert.equal(formatDistance(1584), '0.3 mi');
});

test('sortDrivers orders by pace, natural route code, name, finish time, stops left and issues', () => {
  const a: LiveDriver = {
    ...driver,
    id: 'a',
    name: 'Zoe Ray',
    route: 'CX10',
    pace: 'AHEAD',
    delta: 5,
    completed: 12,
    total: 20,
    finishAt: 300,
    issues: 0,
  };
  const b: LiveDriver = {
    ...driver,
    id: 'b',
    name: 'Amy Lin',
    route: 'CX2',
    pace: 'BEHIND',
    delta: -12,
    completed: 5,
    total: 25,
    finishAt: 500,
    issues: 3,
  };
  const c: LiveDriver = {
    ...driver,
    id: 'c',
    name: 'Max Cole',
    route: null,
    delta: null,
    pace: null,
    completed: 10,
    total: 15,
    finishAt: null,
    issues: 1,
  };
  const ids = (list: LiveDriver[]) => list.map((d) => d.id);
  const atRisk = { ...driver, id: 'risk', delta: -15 };
  const onTime = { ...driver, id: 'onTime', pace: 'ON_TIME', delta: 0 };
  assert.deepEqual(ids(sortDrivers([a, c, onTime, atRisk, b], 'pace', 'asc')), [
    'b',
    'risk',
    'onTime',
    'a',
    'c',
  ]);
  assert.deepEqual(ids(sortDrivers([a, b, c], 'pace', 'asc')), ['b', 'a', 'c']);
  assert.deepEqual(ids(sortDrivers([a, b, c], 'pace', 'desc')), ['a', 'b', 'c']);
  assert.deepEqual(ids(sortDrivers([a, b, c], 'route', 'asc')), ['b', 'a', 'c']);
  assert.deepEqual(ids(sortDrivers([a, b, c], 'route', 'desc')), ['a', 'b', 'c']);
  assert.deepEqual(ids(sortDrivers([a, b, c], 'name', 'asc')), ['b', 'c', 'a']);
  assert.deepEqual(ids(sortDrivers([a, b, c], 'finish', 'asc')), ['a', 'b', 'c']);
  assert.deepEqual(ids(sortDrivers([a, b, c], 'left', 'desc')), ['b', 'a', 'c']);
  assert.deepEqual(ids(sortDrivers([a, b, c], 'issues', 'desc')), ['b', 'c', 'a']);
});

test('issueCode and stopIssueTags map Cortex exception reasons to acronyms and deduplicate per stop', () => {
  assert.equal(issueCode('ACCESS_PROBLEM'), 'UTA');
  assert.equal(issueCode('ADDRESS_NOT_FOUND'), 'UTL');
  assert.equal(issueCode('INCORRECT_ADDRESS'), 'UTL');
  assert.equal(issueCode('NO_SECURE_LOCATION'), 'NSL');
  assert.equal(issueCode('BAD_WEATHER'), 'BW');
  assert.equal(issueCode('UNSAFE_DUE_TO_DOG'), 'DOG');
  assert.equal(issueCode('DAMAGED'), 'DAM');
  assert.equal(issueCode('MISSING'), 'Missing');
  assert.equal(issueCode('LOST'), 'Missing');
  assert.equal(issueCode('OUT_OF_DELIVERY_TIME'), 'OODT');
  assert.equal(issueCode('OUT_OF_DRIVE_TIME'), 'OODT');
  assert.equal(issueCode('PAST_DELIVERY_WINDOW'), 'OODT');
  assert.equal(issueCode('BUSINESS_CLOSED'), 'BC');
  assert.equal(issueCode('CUSTOMER_UNAVAILABLE'), 'CU');
  assert.equal(issueCode('CUSTOMER_REFUSED'), 'CR');
  assert.equal(issueCode('LOCKER_FULL'), 'LF');
  assert.equal(issueCode('LOCKER_ISSUE'), 'LI');
  assert.equal(issueCode('OTP_UNAVAILABLE'), 'OTP');
  assert.equal(issueCode('ORDER_CANCELLED'), 'CAN');
  assert.equal(issueCode('PICKUP_FAILED'), 'Pickup Failed');
  assert.equal(issueCode('INACCESSIBLE_DELIVERY_LOCATION'), 'UTA');
  assert.equal(issueCode('MISSING_OR_INCORRECT_ACCESS_CODE'), 'UTA');
  assert.equal(issueCode('OBJECT_MISSING'), 'Missing');
  assert.equal(issueCode('TR_CANCELLED'), 'CAN');
  assert.equal(issueCode('NO_LOCKER_AVAILABLE'), 'LF');
  assert.equal(issueCode('OTP_NOT_AVAILABLE'), 'OTP');
  assert.equal(formatReason('BUSINESS_CLOSED'), 'Business closed');
  assert.equal(formatReason('OTP_UNAVAILABLE'), 'OTP unavailable');
  assert.equal(
    formatOutcome({ ...baseParcel, status: 'delivered', reason: 'DELIVERED_TO_DOORSTEP' }),
    'Front door',
  );
  assert.equal(
    formatOutcome({ ...baseParcel, status: 'delivered', reason: 'DELIVERED_TO_MAIL_ROOM' }),
    'Mailroom',
  );
  assert.deepEqual(parseTote('Yellow 427'), {
    color: '#eab308',
    label: 'YEL 427',
    name: 'Yellow 427',
  });
  assert.deepEqual(parseTote('Green 118'), {
    color: '#10b981',
    label: 'GRE 118',
    name: 'Green 118',
  });
  assert.equal(parseTote('NA_HA-DW-0863_NVY')?.name, 'Navy 0863');
  assert.equal(parseTote('N/A'), null);
  const parcel: LiveParcel = {
    ...baseParcel,
    id: '1',
    tracking: 'TBA1',
    status: 'issue',
    reason: 'ACCESS_PROBLEM',
    task: 'Delivery',
  };
  const p1Planned = { latitude: 43.62, longitude: -116.39 };
  const p2Planned = { latitude: 43.6202, longitude: -116.39 };
  const stop: LiveStop = {
    id: 's1',
    number: 46,
    address: '722 N Crestmont Dr',
    position: p1Planned,
    plannedAt: null,
    expectedAt: null,
    packages: [
      {
        ...parcel,
        address: '722 N Crestmont Dr',
        plannedPosition: p1Planned,
        position: { latitude: 43.62008, longitude: -116.39 },
        notes: ['Gate #12'],
        accessCodes: ['#12'],
        animal: true,
      },
      {
        ...parcel,
        id: '2',
        reason: 'ACCESS_PROBLEM',
        address: '722 N Crestmont Dr',
        notes: ['Gate #12'],
      },
      {
        ...parcel,
        id: '3',
        reason: 'DAMAGED',
        address: '726 N Crestmont Dr',
        plannedPosition: p2Planned,
      },
      {
        ...parcel,
        id: '4',
        status: 'delivered',
        reason: 'DELIVERED_TO_DOORSTEP',
        address: '726 N Crestmont Dr',
        plannedPosition: p2Planned,
        position: { latitude: 43.6203, longitude: -116.39 },
      },
    ],
  };
  assert.deepEqual(stopIssueTags(stop), [
    { code: 'UTA', full: 'Access problem' },
    { code: 'DAM', full: 'Damaged' },
  ]);
  const grouped = stopLocations(stop);
  assert.equal(grouped.multiLocation, true);
  assert.equal(grouped.animal, true);
  assert.equal(grouped.groups.length, 2);
  assert.equal(grouped.groups[0]!.index, 1);
  assert.equal(grouped.groups[1]!.index, 2);
  assert.deepEqual(grouped.groups[1]!.planned, p2Planned);
  assert.equal(grouped.groups[0]!.scans[0]!.locIndex, 1);
  assert.equal(grouped.groups[1]!.scans[0]!.locIndex, 2);
  assert.ok(grouped.groups[0]!.maxFeet! > 20 && grouped.groups[0]!.maxFeet! < 40);
  assert.deepEqual(grouped.groups[0]!.notes, ['Gate #12']);
  assert.deepEqual(grouped.groups[0]!.accessCodes, ['#12']);
  // Distinct addressIds keep separate locations even when display strings match.
  const sameTextStop: LiveStop = {
    ...stop,
    packages: [
      { ...parcel, id: 'u1', addressId: 'addr-1', address: '123 Main St' },
      { ...parcel, id: 'u2', addressId: 'addr-2', address: '123 Main St' },
    ],
  };
  assert.equal(stopLocations(sameTextStop).groups.length, 2);
});

test('a detail patch replaces changed stops and estimates only on its own base', () => {
  const stop: LiveStop = {
    id: 'alpha',
    number: 1,
    plannedAt: null,
    expectedAt: 3,
    address: null,
    position: null,
    packages: [{ ...baseParcel, status: 'left' }],
  };
  const other = { ...stop, number: 2, id: 'beta' };
  const delivered = { ...stop, packages: [{ ...baseParcel, status: 'delivered' }] };
  const base = { id: 'route', cursor: 'one', updatedAt: 1, stops: [stop, other] };
  const patch: LiveRoutePatch = {
    id: base.id,
    cursor: 'two',
    base: 'one',
    updatedAt: 2,
    count: 2,
    changes: [[0, delivered]],
    estimates: [[1, null]],
  };
  assert.deepEqual(applyDetail(base, patch), {
    ...base,
    updatedAt: 2,
    cursor: 'two',
    stops: [delivered, { ...other, expectedAt: null }],
  });
  assert.equal(base.stops[0], stop);
  assert.equal(other.expectedAt, 3);
  assert.equal(applyDetail(base, { ...patch, base: 'expired' }), undefined);
  assert.equal(applyDetail(base, { ...patch, estimates: [[0, 3]] }), undefined);
  assert.equal(applyDetail(base, { ...patch, changes: [[0, other]] }), undefined);
  assert.equal(applyDetail(base, { ...patch, count: 3 }), undefined);
});

test('a partial stop appears immediately, retries once and cancels when closed', async (t) => {
  t.mock.timers.enable({ apis: ['setTimeout'] });
  const received: string[] = [];
  let reads = 0;
  function open() {
    const controller = new AbortController();
    loadStop(
      controller.signal,
      (parcels) => received.push(...parcels.map((p) => p.id)),
      async () => ({
        stopId: 'stop',
        parcels: [{ id: String(++reads), notes: [], accessCodes: [], tote: null }],
        retryAfterMs: 30_000,
      }),
    );
    return controller;
  }
  const flush = () => new Promise<void>((resolve) => setImmediate(resolve));
  open();
  await flush();
  assert.deepEqual(received, ['1']);
  t.mock.timers.tick(29_999);
  assert.equal(reads, 1);
  t.mock.timers.tick(1_000);
  await flush();
  assert.deepEqual(received, ['1', '2']);
  t.mock.timers.tick(60_000);
  assert.equal(reads, 2);
  const second = open();
  await flush();
  second.abort();
  t.mock.timers.tick(60_000);
  assert.equal(reads, 3);
  const closed = open();
  closed.abort();
  await flush();
  assert.deepEqual(received, ['1', '2', '3']);
});
