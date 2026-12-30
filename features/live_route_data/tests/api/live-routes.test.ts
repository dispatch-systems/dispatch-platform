import { createHash } from 'node:crypto';
import { mkdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { gzipSync } from 'node:zlib';
import test from 'node:test';
import assert from 'node:assert/strict';
import { fixture, until } from '../../../../core/shell/tests/support/support.js';
import { jobSucceeded } from '../../../../core/collection/tests/support/collect.js';
import { connectCortex } from '../../../../collectors/cortex/tests/support/connect.js';
import type { LiveRoutes } from '../../api/generated/LiveRoutes.js';
import type { LiveRouteDetail } from '../../api/generated/LiveRouteDetail.js';
import type { LiveStopPopup } from '../../api/index.js';
import type { LiveOverview } from '../../api/generated/LiveOverview.js';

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
  await set('live_route_data.address_data', false);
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
  // A signed-out map tile is identical across DSPs. No route permission or cookie is involved.
  const { houseNumbersVersion } = roster.value as LiveRoutes;
  assert.match(houseNumbersVersion!, /^[0-9a-f]{16}$/);
  const base = f.env.DISPATCH_ORIGIN + '/map-tiles/house-numbers/';
  const tiles = base + houseNumbersVersion;
  const number = await fetch(tiles + '/16/11580/23926.mvt');
  assert.equal(number.status, 200);
  assert.equal(number.headers.get('content-type'), 'application/vnd.mapbox-vector-tile');
  assert.equal(number.headers.get('content-encoding'), 'gzip');
  assert.equal(number.headers.get('cache-control'), 'public, max-age=2592000, immutable');
  assert.equal(number.headers.get('set-cookie'), null);
  assert.ok(Buffer.from(await number.arrayBuffer()).includes('housenumber'));
  const empty = await fetch(tiles + '/16/0/0.mvt');
  assert.equal(empty.status, 200);
  assert.equal((await empty.arrayBuffer()).byteLength, 0);
  for (const url of [
    base + 'old/16/0/0.mvt',
    tiles + '/15/0/0.mvt',
    tiles + '/16/65536/0.mvt',
    tiles + '/16/0/00.mvt',
    tiles + '/16/0/0.mvt?driver=1',
  ]) {
    const refused = await fetch(url);
    assert.equal(refused.status, 404, url);
    assert.equal(refused.headers.get('cache-control'), 'no-store');
  }
  const lookup = path + '/addresses/' + houseNumbersVersion + '/5790/11963';
  // The map grant covers public numbers and this DSP's private labels. It
  // cannot unlock either source of full addresses on its own.
  const current = path + '/map-data/current';
  assert.equal((await owner.get(current)).value, null);
  const overlay = {
    base: houseNumbersVersion,
    edition: 'demo',
    version: 'd'.repeat(32),
    bounds: [2895, 5981, 2895, 5981],
  };
  const directory = join(
    f.root,
    'data/preview/route-maps',
    createHash('sha256').update(dsp.id).digest('hex'),
  );
  mkdirSync(join(directory, overlay.version), { recursive: true });
  const activate = (base: string | null) =>
    writeFileSync(join(directory, 'current.json'), JSON.stringify({ ...overlay, base }));
  const labelFile = gzipSync('private number');
  const detailFile = gzipSync('private address');
  writeFileSync(join(directory, overlay.version, '14-2895-5981.gz'), labelFile);
  writeFileSync(join(directory, overlay.version, '15-5790-11963.gz'), detailFile);
  const layer = path + '/map-data/' + overlay.version;
  const privateLabel = layer + '/14/2895/5981';
  const privateDetail = layer + '/15/5790/11963';
  writeFileSync(
    join(directory, 'current.json'),
    JSON.stringify({ ...overlay, version: overlay.version.toUpperCase() }),
  );
  assert.equal((await owner.get(current)).status, 503);
  activate(overlay.base);
  assert.deepEqual((await owner.get(current)).value, overlay);
  const label = await f.raw(privateLabel, undefined, owner.headers);
  assert.equal(label.headers.get('cache-control'), 'no-store');
  assert.deepEqual(Buffer.from(await label.arrayBuffer()), labelFile);
  for (const blocked of [lookup, privateDetail, layer + '/015/5790/11963', layer + '/14/065/2'])
    assert.equal((await f.raw(blocked, undefined, owner.headers)).status, 404, blocked);
  await set('live_route_data.address_data', true);
  const extra = await f.raw(privateDetail, undefined, owner.headers);
  assert.equal(extra.headers.get('cache-control'), 'no-store');
  const pair = Buffer.from(await extra.arrayBuffer());
  const cut = 4 + pair.readUInt32BE(0);
  assert.deepEqual(pair.subarray(cut), detailFile);
  assert.equal((await owner.get(layer + '/17/0/0')).status, 404);
  assert.equal((await owner.get(layer + '/16/0/0')).status, 404);
  assert.equal((await owner.get(layer + '/14/065/2')).status, 404);
  assert.equal((await owner.get(layer + '/15/0/0')).status, 404);
  // An empty pair remains valid within a sparse catalog.
  const sparse = { ...overlay, bounds: [0, 0, 2895, 5981] };
  writeFileSync(join(directory, 'current.json'), JSON.stringify(sparse));
  const absent = await f.raw(layer + '/15/0/0', undefined, owner.headers);
  activate(overlay.base);
  assert.equal(absent.status, 200);
  assert.deepEqual(Buffer.from(await absent.arrayBuffer()), Buffer.alloc(4));
  for (const url of [current, privateLabel, privateDetail]) {
    const unsigned = await f.raw(url);
    assert.ok([401, 403].includes(unsigned.status), url);
  }
  assert.equal(
    (await owner.get(privateDetail.replace(overlay.version, 'e'.repeat(32)))).status,
    404,
  );
  activate('b'.repeat(16));
  assert.equal((await owner.get(current)).value, null);
  assert.equal((await owner.get(privateDetail)).status, 404);
  activate(overlay.base);
  const address = await f.raw(lookup, undefined, owner.headers);
  assert.equal(address.status, 200);
  assert.equal(address.headers.get('cache-control'), 'no-store');
  assert.equal(address.headers.get('content-type'), 'application/octet-stream');
  const publicData = Buffer.from(await address.arrayBuffer());
  assert.equal(publicData.readUInt16BE(), 0x1f8b);
  assert.deepEqual(pair.subarray(4, cut), publicData);
  assert.equal((await owner.get(lookup.replace(houseNumbersVersion!, 'old'))).status, 404);
  assert.equal((await owner.get(lookup.replace('/5790/', '/32768/'))).status, 404);
  const feed = '/api/dsp/live-route-updates?after=expired';
  const refreshed = await owner.get(feed);
  assert.equal(refreshed.status, 200, refreshed.body);
  assert.equal(refreshed.headers.get('cache-control'), 'no-store');
  assert.deepEqual(refreshed.value.fleet, roster.value);
  const overview = '/api/dsp/live-route-stops?view=';
  const all = overview + 'all';
  assert.equal((await owner.get(overview + 'unknown')).status, 400);
  assert.equal((await owner.read(all)).loaded, 0);
  const opening =
    overview +
    'route&route=' +
    encodeURIComponent(drivers[1]!.id) +
    '&scope=' +
    encodeURIComponent((roster.value as LiveRoutes).mapScope!) +
    '&assignment=' +
    drivers[1]!.assignmentAt;
  const popup = opening.replace('view=route', 'view=stop') + '&stop=stop-2-2';
  assert.equal((await owner.get(opening)).value, null);
  assert.equal((await owner.get(popup)).value, null);
  assert.equal((await owner.get(opening.replace('view=route', 'view=stop'))).status, 400);
  assert.equal((await owner.read(all)).loaded, 0);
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
    detail.stops.map((s) => [s.id, s.number]),
    [['stop-2-2', 1]],
  );
  assert.deepEqual(
    detail.stops[0]!.packages.map((p) => p.status),
    ['delivered', 'issue'],
  );
  const stops = await owner.get(all);
  assert.equal(stops.headers.get('cache-control'), 'no-store');
  const summary = stops.value as LiveOverview;
  assert.deepEqual([summary.loaded, summary.completed, summary.left, summary.issues], [1, 0, 0, 1]);
  const first = detail.stops[0]!;
  assert.deepEqual(summary.routes, [
    {
      id: detail.id,
      assignmentAt: drivers[1]!.assignmentAt,
      stops: [
        {
          id: first.id,
          number: 1,
          address: first.address,
          position: first.position,
          state: 'issue',
          reason: first.packages[1]!.reason,
        },
      ],
    },
  ]);
  const card = await owner.get(popup);
  assert.equal(card.headers.get('cache-control'), 'no-store');
  const selected = card.value as LiveStopPopup;
  assert.deepEqual([selected.id, selected.number, selected.state], ['stop-2-2', 1, 'issue']);
  assert.deepEqual([selected.summary.count, selected.summary.locations], [2, 2]);
  assert.equal(selected.summary.executedAt, first.packages[1]!.executedAt);
  assert.deepEqual(
    selected.packages.map((p) => [p.status, p.tracking]),
    [
      ['delivered', 'TBA000000000001'],
      ['issue', 'TBA000000000002'],
    ],
  );
  assert.equal((await owner.get(popup.replace('stop-2-2', 'stop-2-1'))).value, null);
  assert.equal((await owner.get(popup.replace('&scope=', '&scope=old'))).value, null);
  assert.equal((await owner.get(popup.replace(/assignment=\d+/, 'assignment=0'))).status, 404);
  const earlyMap = await owner.get(opening);
  assert.equal(earlyMap.headers.get('cache-control'), 'no-store');
  assert.deepEqual(earlyMap.value, summary.routes![0]);
  assert.equal((await owner.get(opening.replace('&scope=', '&scope=old'))).value, null);
  assert.equal((await owner.get(opening.replace(/assignment=.*/, 'assignment=0'))).status, 404);
  assert.equal((await owner.read(overview + 'drivers')).routes, null);
  assert.equal(
    (await owner.read(all + '&after=' + encodeURIComponent(summary.cursor))).routes,
    null,
  );
  const marked = (await owner.read(
    overview + 'issues&after=' + encodeURIComponent(summary.cursor),
  )) as LiveOverview;
  assert.equal(marked.packageIssues, 1);
  assert.deepEqual(marked.routes, [
    {
      ...summary.routes![0],
      stops: [
        {
          ...summary.routes![0]!.stops[0],
          exceptions: [
            {
              kind: 'undeliverable',
              tracking: first.packages[1]!.tracking,
              reason: first.packages[1]!.reason,
            },
          ],
        },
      ],
    },
  ]);
  assert.equal((await owner.get(`${path}/unknown`)).status, 404);
  await member.select(dsp.id);
  for (const url of [
    path,
    all,
    opening,
    popup,
    opened,
    changed,
    feed,
    lookup,
    current,
    privateLabel,
    privateDetail,
  ])
    assert.equal((await member.get(url)).status, 403);
  const off = await set('live_route_data.map', false);
  assert.ok(off.permissions.includes('live_route_data.manage'));
  for (const url of [
    path,
    all,
    opening,
    popup,
    opened,
    changed,
    feed,
    lookup,
    current,
    privateLabel,
    privateDetail,
  ])
    assert.equal((await owner.get(url)).status, 403);
  // An equally privileged session with the same map edition cannot use another
  // DSP's version, even with the exact same tile coordinates.
  const other = owner.session.dsps.find((d: { name: string }) => d.name === 'Summit Delivery');
  for (const feature of [
    'live_route_data',
    'live_route_data.map',
    'live_route_data.address_data',
  ]) {
    const changed = await owner.post('/api/platform/dsps/' + other.id + '/features', {
      feature,
      enabled: true,
    });
    assert.equal(changed.status, 200, changed.body);
  }
  await owner.select(other.id);
  assert.equal((await owner.get(all)).status, 404);
  assert.equal((await owner.get(popup)).status, 404);
  assert.equal((await owner.get(current)).value, null);
  for (const url of [privateLabel, privateDetail])
    assert.equal((await f.raw(url, undefined, owner.headers)).status, 404);

  // A separately installed common layer is available in either authorized
  // view, never through a guessed tenant path or an expired window.
  const shared = join(directory, '..', 'shared');
  const generation = 'a'.repeat(32);
  const key = '00b40175'; // zoom-10 parent of 2895,5981
  const local = { ...overlay, version: key + 'f'.repeat(24) };
  const area = current + '?window=' + key;
  const common = path + '/map-data/' + local.version;
  const numbers = common + '/14/2895/5981';
  const addressPoint = common + '/15/5790/11963';
  mkdirSync(join(shared, generation), { recursive: true });
  writeFileSync(join(shared, generation, key + '.json'), JSON.stringify(local));
  writeFileSync(join(shared, generation, '14-2895-5981.gz'), labelFile);
  writeFileSync(join(shared, generation, '15-5790-11963.gz'), detailFile);
  writeFileSync(join(shared, 'current.json'), JSON.stringify({ ...overlay, version: generation }));
  assert.deepEqual((await owner.get(area)).value, local);
  assert.equal((await owner.get(current + '?window=00010001')).value, null);
  assert.equal((await owner.get(current + '?window=ffffffff')).status, 404);
  assert.equal((await owner.get(common + '/14/2895/5982')).status, 404);
  assert.equal((await f.raw(addressPoint, undefined, owner.headers)).status, 200);
  await owner.select(dsp.id);
  assert.equal((await owner.get(area)).status, 403);
  await set('live_route_data.map', true);
  await set('live_route_data.address_data', false);
  assert.deepEqual((await owner.get(area)).value, local);
  const sharedLabel = await f.raw(numbers, undefined, owner.headers);
  assert.equal(sharedLabel.headers.get('cache-control'), 'no-store');
  assert.deepEqual(Buffer.from(await sharedLabel.arrayBuffer()), labelFile);
  assert.equal((await owner.get(addressPoint)).status, 404);
  writeFileSync(
    join(shared, 'current.json'),
    JSON.stringify({ ...overlay, version: generation, bounds: [] }),
  );
  assert.equal((await owner.get(numbers)).status, 404);
});
