import test from 'node:test';
import assert from 'node:assert/strict';
import { fixture, until } from '../../../../core/shell/tests/support/support.js';
import { jobSucceeded } from '../../../../core/collection/tests/support/collect.js';
import { connectCortex } from '../../../../collectors/cortex/tests/support/connect.js';
import type { LiveRoutes } from '../../api/generated/LiveRoutes.js';
import type { LiveRouteDetail } from '../../api/generated/LiveRouteDetail.js';

test('the live map and a selected route require the separate part and permission for this DSP', async (t) => {
  const f = await fixture();
  t.after(f.close);
  const owner = await f.client();
  const member = await f.client('member@dispatch.test');
  // Keep the DSP inside its collection window at any hour.
  const ahead = 11 - new Date().getUTCHours();
  const timezone = `Etc/GMT${ahead > 0 ? '-' : '+'}${Math.abs(ahead)}`;
  const dsp = await connectCortex(owner, timezone);
  // A completed day establishes the scope and releases the fixture's sign-in session.
  const queued = await owner.post('/api/dsp/routes/collect', { requestId: 'scope' });
  assert.equal(queued.status, 202, queued.body);
  await jobSucceeded(owner, '/api/dsp/routes/jobs', queued.value[0].id);
  const path = '/api/dsp/live-routes';
  const switches = `/api/platform/dsps/${dsp.id}/features`;
  const set = async (feature: string, enabled: boolean) => {
    const changed = await owner.post(switches, { feature, enabled });
    assert.equal(changed.status, 200, changed.body);
    return owner.select(dsp.id);
  };
  await set('live_route_data', true);
  await set('live_route_data.map', true);
  await until(async () => (await owner.read(path)).updatedAt !== null);
  const roster = await owner.get(path);
  assert.equal(roster.headers.get('cache-control'), 'no-store');
  const { fixture: demo, drivers, intervalSeconds, timezone: zone } = roster.value as LiveRoutes;
  assert.deepEqual([demo, intervalSeconds, zone], [true, 60, timezone]);
  assert.deepEqual(
    drivers.map((d) => [d.route, d.position]),
    [
      ['CX101', null],
      ['CX102', null],
    ],
  );
  const feed = '/api/dsp/live-route-updates?after=expired';
  const refreshed = await owner.get(feed);
  assert.equal(refreshed.status, 200, refreshed.body);
  assert.equal(refreshed.headers.get('cache-control'), 'no-store');
  assert.deepEqual(refreshed.value.fleet, roster.value);
  const opened = `${path}/${drivers[1]!.id}`;
  const response = await owner.get(opened);
  assert.equal(response.status, 200, response.body);
  assert.equal(response.headers.get('cache-control'), 'no-store');
  const detail = response.value as LiveRouteDetail;
  assert.equal(detail.id, drivers[1]!.id);
  const changed = opened + '?assignment=' + drivers[1]!.assignmentAt + '&after=' + detail.cursor;
  const patch = await owner.get(changed);
  assert.equal(patch.headers.get('cache-control'), 'no-store');
  assert.deepEqual(patch.value.changes, []);
  assert.equal(patch.value.base, detail.cursor);
  assert.deepEqual((await owner.get(opened + '?after=expired')).value, detail);
  assert.equal((await owner.get(opened + '?assignment=0')).status, 404);
  assert.equal(
    (await owner.get(opened + '/stops/' + detail.stops[0]!.id + '?assignment=0')).status,
    404,
  );
  assert.deepEqual(
    detail.stops[1]!.packages.map((p) => p.status),
    ['delivered', 'issue'],
  );
  assert.equal((await owner.get(`${path}/unknown`)).status, 404);
  await member.select(dsp.id);
  for (const url of [path, opened, changed, feed])
    assert.equal((await member.get(url)).status, 403);
  const off = await set('live_route_data.map', false);
  assert.ok(off.permissions.includes('live_route_data.manage'));
  for (const url of [path, opened, changed, feed]) assert.equal((await owner.get(url)).status, 403);
});
