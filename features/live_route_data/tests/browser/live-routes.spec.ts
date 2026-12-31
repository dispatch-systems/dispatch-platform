import { createHash } from 'node:crypto';
import { mkdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { PbfWriter } from 'pbf';
import type { Page } from '@playwright/test';
import type { VectorSourceSpecification } from 'maplibre-gl';
import {
  atPage,
  test,
  expect,
  login,
  openDsp,
  type Dispatch,
} from '../../../../core/shell/tests/support/fixtures.js';
import type {
  LiveDriver,
  LiveMapRoute,
  LiveOverview,
  LiveRouteDetail,
  LiveRoutePatch,
  LiveStopPopup,
  LiveRoutes,
  LiveUpdates,
} from '../../api/index.js';

function tileAt([lon, lat]: [number, number], zoom: number) {
  const n = 2 ** zoom;
  const rad = (lat * Math.PI) / 180;
  const x = Math.floor(((lon + 180) / 360) * n);
  const y = Math.floor(((1 - Math.log(Math.tan(rad) + 1 / Math.cos(rad)) / Math.PI) / 2) * n);
  return `${zoom}/${x}/${y}.pbf`;
}

async function openMap(page: Page, dispatch: Dispatch, addresses: boolean | 'private' = false) {
  const owner = await dispatch.client();
  const north = owner.session.dsps.find((d: { name: string }) => d.name === 'Northline Logistics');
  const parts = ['live_route_data', 'live_route_data.map', 'live_route_data.address_data'];
  for (const feature of parts) {
    const reply = await owner.post('/api/platform/dsps/' + north.id + '/features', {
      feature,
      enabled: feature !== 'live_route_data.address_data' || !!addresses,
    });
    expect(reply.status, reply.body).toBe(200);
  }
  if (addresses === 'private') {
    // Put the bundled demo address in the private layer only. Exercise the real
    // session, edition, file reader and gzip decoder at both zoom levels.
    await owner.select(north.id);
    const path = '/api/dsp/live-routes';
    const { houseNumbersVersion: base } = await owner.read(path);
    const version = 'c'.repeat(32);
    const folder = join(
      dispatch.root,
      'data/preview/route-maps',
      createHash('sha256').update(north.id).digest('hex'),
    );
    mkdirSync(join(folder, version), { recursive: true });
    writeFileSync(
      join(folder, 'current.json'),
      JSON.stringify({ base, edition: 'demo', version, bounds: [2895, 5981, 2895, 5981] }),
    );
    for (const y of [11962, 11963]) {
      const response = await dispatch.raw(
        path + '/addresses/' + base + '/5790/' + y,
        undefined,
        owner.headers,
      );
      expect(response.ok).toBe(true);
      writeFileSync(
        join(folder, version, '15-5790-' + y + '.gz'),
        Buffer.from(await response.arrayBuffer()),
      );
    }
    let busy = true;
    await page.route('**/api/dsp/live-routes/map-data/*/15/**', async (route) => {
      if (busy) {
        busy = false;
        return route.fulfill({ status: 503, json: { error: 'platform_busy' } });
      }
      const response = await route.fetch();
      const packet = await response.body();
      const privateTile = packet.subarray(4 + packet.readUInt32BE(0));
      // Simulate a gap in the public data without changing the bundled archive.
      await route.fulfill({ response, body: Buffer.concat([Buffer.alloc(4), privateTile]) });
    });
  }
  await login(page);
  await openDsp(page, 'Northline Logistics');
  await page.getByRole('link', { name: 'Live Routes', exact: true }).click();
  await atPage(page, 'dsp:live-routes');
  return page.getByRole('region', { name: 'Route map' });
}

test.describe('copying a map address', () => {
  test.use({ hasTouch: true });

  test('Maps without Address data loads labels and makes no address request', async ({
    page,
    dispatch,
  }) => {
    await page.emulateMedia({ reducedMotion: 'reduce' });
    const requests: string[] = [];
    page.on('request', (request) => {
      if (/live-routes\/(addresses\/|map-data\/[^/]+\/15\/)/.test(request.url()))
        requests.push(request.url());
    });
    const map = await openMap(page, dispatch);
    await page.getByRole('searchbox', { name: 'Search drivers' }).fill('CX174');
    await map.getByRole('button', { name: 'Fit map' }).click();
    const tile = page.waitForResponse('**/map-tiles/house-numbers/*/16/11580/23925.mvt');
    for (let i = 0; i < 2; i++) await map.getByRole('button', { name: 'Zoom in' }).click();
    expect((await tile).ok()).toBeTruthy();
    const box = (await map.locator('canvas').boundingBox())!;
    await page.mouse.click(box.x + box.width / 2 + 97, box.y + box.height / 2 - 93, {
      button: 'right',
    });
    await expect(map.getByRole('group', { name: 'Map address' })).toHaveCount(0);
    expect(requests).toEqual([]);
  });

  test('a private addition supplies a missing address and no details load while browsing', async ({
    page,
    dispatch,
  }) => {
    await page.emulateMedia({ reducedMotion: 'reduce' });
    const details: string[] = [];
    page.on('request', (request) => {
      if (/map-data\/[^/]+\/15\//.test(request.url())) details.push(request.url());
    });
    const labels = page.waitForResponse('**/map-data/*/14/2895/5981');
    const map = await openMap(page, dispatch, 'private');
    await page.getByRole('searchbox', { name: 'Search drivers' }).fill('CX174');
    await map.getByRole('button', { name: 'Fit map' }).click();
    const tile = page.waitForResponse('**/map-tiles/house-numbers/*/16/11580/23925.mvt');
    for (let i = 0; i < 2; i++) await map.getByRole('button', { name: 'Zoom in' }).click();
    await tile;
    expect((await labels).ok()).toBe(true);
    expect(details).toEqual([]);
    const box = (await map.locator('canvas').boundingBox())!;
    await page.mouse.click(box.x + box.width / 2 + 97, box.y + box.height / 2 - 93, {
      button: 'right',
    });
    const card = map.getByRole('group', { name: 'Map address' });
    await expect(card).toContainText('2102 N LARK PL');
    await expect(card.getByRole('button', { name: 'Copy address', exact: true })).toBeVisible();
    expect(details.length).toBeGreaterThan(1);
  });

  test('the mobile bar reveals a nearby pin without shifting it off its house', async ({
    page,
    dispatch,
  }) => {
    await page.emulateMedia({ reducedMotion: 'reduce' });
    const map = await openMap(page, dispatch, true);
    await page.setViewportSize({ width: 390, height: 844 });
    await page.getByRole('searchbox', { name: 'Search drivers' }).fill('CX174');
    await map.getByRole('button', { name: 'Fit map' }).click();
    const tile = page.waitForResponse('**/map-tiles/house-numbers/*/16/11580/23925.mvt');
    for (let i = 0; i < 2; i++) await map.getByRole('button', { name: 'Zoom in' }).click();
    await tile;
    const box = (await map.locator('canvas').boundingBox())!;
    const x = box.x + box.width / 2 + 97;
    const y = box.y + box.height / 2 - 93;
    // Pan the demo house into the area the bar will cover.
    const bottom = box.y + box.height - 33;
    // Start to the right of the pace legend, on the map.
    const dragX = box.x + box.width - 60;
    await page.mouse.move(dragX, y - 35);
    await page.mouse.down();
    await page.mouse.move(dragX, bottom - 35, { steps: 18 });
    await page.mouse.up();
    const card = map.getByRole('group', { name: 'Map address' });
    const cdp = await page.context().newCDPSession(page);
    await cdp.send('Input.dispatchTouchEvent', {
      type: 'touchStart',
      touchPoints: [{ x: x - 65, y: bottom }],
    });
    await expect(card).toContainText('Nearby');
    await cdp.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] });
    const pin = (await map.locator('.lr-address-pin').boundingBox())!;
    expect(pin.y + pin.height).toBeLessThan((await card.boundingBox())!.y);
    await page.keyboard.press('Escape');
    await page.mouse.click(pin.x + pin.width / 2, pin.y + pin.height / 2, { button: 'right' });
    await expect(card).toContainText('2102 N LARK PL');
    await expect(card).not.toContainText('Nearby');
  });

  test('only a deliberate selection offers the address of the selected house', async ({
    page,
    dispatch,
  }) => {
    await page.emulateMedia({ reducedMotion: 'reduce' });
    const map = await openMap(page, dispatch, true);
    const search = page.getByRole('searchbox', { name: 'Search drivers' });
    await search.fill('CX174');
    await map.getByRole('button', { name: 'Fit map' }).click();
    const card = map.getByRole('group', { name: 'Map address' });
    const copy = card.getByRole('button', { name: 'Copy address', exact: true });
    const canvas = map.locator('canvas');
    await expect(canvas).toBeVisible();
    const tile = page.waitForResponse('**/map-tiles/house-numbers/*/16/11580/23925.mvt');
    for (let i = 0; i < 2; i++) await map.getByRole('button', { name: 'Zoom in' }).click();
    await tile;
    const box = (await canvas.boundingBox())!;
    // At zoom 18, the bundled house is just northeast of the CX174 driver.
    const x = box.x + box.width / 2 + 97,
      y = box.y + box.height / 2 - 93;
    const cdp = await page.context().newCDPSession(page);
    const hold = () =>
      cdp.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [{ x, y }] });
    await hold();
    await expect(card).toBeVisible();
    await cdp.send('Input.dispatchTouchEvent', { type: 'touchCancel', touchPoints: [] });
    await expect(card).toBeHidden();
    await hold();
    await expect(copy).toBeVisible();
    await cdp.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] });
    await expect(card).toContainText('Meridian, ID 83646');
    await expect(card).not.toContainText('Nearby');
    await page.keyboard.press('Escape');
    await expect(card).toBeHidden();
    await page.mouse.click(x, y, { button: 'right' });
    await expect(card).toContainText('2102 N LARK PL');
    await expect(card).not.toContainText('Nearby');
    // A stale supplement now overlaps the street roof. Preserve the original
    // number and address so only the overlap can block the direct selection.
    await page.keyboard.press('Escape');
    const stale = new PbfWriter();
    stale.writeMessage(
      3,
      (_, layer) => {
        layer.writeStringField(1, 'footprint');
        layer.writeVarintField(15, 2);
        layer.writeMessage(
          2,
          (_, feature) => {
            feature.writeVarintField(3, 3);
            feature.writePackedVarint(4, [9, 0, 0, 26, 8192, 0, 0, 8192, 8191, 0, 15]);
          },
          null,
        );
      },
      null,
    );
    const path = '**/map-tiles/house-numbers/*/16/11580/23925.mvt';
    await page.route(path, async (route) => {
      const response = await route.fetch();
      await route.fulfill({
        response,
        body: Buffer.concat([await response.body(), stale.finish()]),
      });
    });
    await page.mouse.click(x, y, { button: 'right' });
    await expect(card).toContainText('No address');
    await expect(copy).toHaveCount(0);
    await page.unroute(path);
    // A long press in the road picks the same pin, labeled as approximate.
    await page.keyboard.press('Escape');
    await cdp.send('Input.dispatchTouchEvent', {
      type: 'touchStart',
      touchPoints: [{ x: x - 65, y }],
    });
    await expect(card).toContainText(/Nearby · [0-9]+ ft/);
    await cdp.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] });
    await expect(card).toContainText('2102 N LARK PL');
    // The house is already visible. A desktop selection must not pan the
    // viewport, even when the inner canvas wrapper has no layout height.
    const marker = (await map.locator('.lr-address-pin').boundingBox())!;
    expect(Math.abs(marker.y + marker.height / 2 - y)).toBeLessThan(20);
    expect(Math.abs(marker.x + marker.width / 2 - x)).toBeLessThan(20);
    // Headless Chromium denies clipboard writes by default. Limit this to the test DSP.
    await page
      .context()
      .grantPermissions(['clipboard-write'], { origin: new URL(page.url()).origin });
    await copy.click();
    await expect(card.getByRole('button', { name: 'Copied' })).toBeVisible();
    await search.fill('');
    await page.keyboard.press('ControlOrMeta+v');
    await expect(search).toHaveValue('2102 N LARK PL, Meridian, ID 83646');
  });
});

const driver = (name: string, longitude: number): LiveDriver => ({
  id: name,
  name,
  position: { latitude: 43.62, longitude },
  route: null,
  phone: null,
  van: null,
  pace: 'ON_TIME',
  planned: 1,
  assists: [],
  delta: 0,
  completed: 1,
  total: 10,
  packages: 10,
  delivered: 1,
  remaining: 9,
  assignmentAt: 1,
  positionAt: null,
  issues: 0,
  finishAt: null,
});

test('Issues retains untouched rows across polls and clears the old assignment before a new response', async ({
  page,
  dispatch,
}) => {
  const alex = driver('Alex Gray', -116.39);
  const casey = driver('Casey Lee', -116.42);
  const roster = (n: number): LiveRoutes => ({
    fixture: false,
    houseNumbersVersion: null,
    updatedAt: n,
    cursor: String(n),
    mapScope: n === 3 ? 'replacement' : 'continuous',
    drivers: n === 3 ? [{ ...alex, assignmentAt: 3 }] : [alex, casey],
    timezone: 'America/Denver',
    intervalSeconds: 60,
  });
  const row = (d: LiveDriver, tracking: string) => ({
    id: d.id,
    assignmentAt: d.assignmentAt,
    stops: [
      {
        id: 'stop',
        number: 1,
        address: 'Example St',
        position: d.position,
        state: 'issue' as const,
        reason: null,
        exceptions: [{ kind: 'missing' as const, tracking, reason: null }],
      },
    ],
  });
  function gate() {
    let resolve!: () => void;
    const promise = new Promise<void>((done) => {
      resolve = done;
    });
    return { promise, resolve };
  }
  const changes = [gate(), gate()];
  const pending = gate();
  let n = 1;
  await page.route('https://tiles.openfreemap.org/**', (r) => r.abort());
  await page.route('**/api/dsp/live-routes', (r) => r.fulfill({ json: roster(n) }));
  await page.route('**/api/dsp/live-route-updates?*', async (r) => {
    const change = changes[n - 1];
    if (!change) {
      await pending.promise;
      return r.abort();
    }
    await change.promise;
    const fleet = roster(++n);
    await r.fulfill({ json: { cursor: fleet.cursor, fleet, positions: [] } satisfies LiveUpdates });
  });
  const cursors: (string | null)[] = [];
  const delayed = gate();
  const popups: string[] = [];
  await page.route('**/api/dsp/live-route-stops?*', async (r) => {
    const query = new URL(r.request().url()).searchParams;
    if (query.get('view') === 'stop') {
      const route = query.get('route')!;
      const at = n;
      popups.push(route);
      expect(query.get('stop')).toBe('stop');
      expect(query.get('scope')).toBe('continuous');
      expect(query.get('assignment')).toBe('1');
      if (route === casey.id) await delayed.promise;
      return r.fulfill({
        json: {
          id: 'stop',
          number: 1,
          updatedAt: at,
          state: 'issue',
          summary: {
            count: 1,
            locations: 1,
            plannedAt: null,
            expectedAt: null,
            executedAt: null,
            feet: null,
            animal: false,
          },
          packages:
            at === 2
              ? []
              : [
                  {
                    tracking: 'Selected-' + route,
                    driverAid: null,
                    status: 'issue',
                    reason: 'OBJECT_MISSING',
                    location: null,
                    notes: [],
                    accessCodes: ['1234'],
                    tote: null,
                  },
                ],
        } satisfies LiveStopPopup,
      });
    }
    if (query.get('view') !== 'issues')
      return r.fulfill({
        json: {
          updatedAt: n,
          cursor: 'drivers',
          loaded: 2,
          left: 0,
          completed: 0,
          issues: 2,
          packageIssues: 2,
          refreshing: false,
          routes: null,
        } satisfies LiveOverview,
      });
    const step = n;
    cursors.push(query.get('since'));
    if (step === 3) await pending.promise;
    const count = step === 1 ? 2 : 1;
    await r.fulfill({
      json: {
        updatedAt: step,
        cursor: 'issues-' + step,
        base: step === 2 ? 'issues-1' : undefined,
        loaded: step === 3 ? 1 : 2,
        left: 0,
        completed: step === 2 ? 1 : 0,
        issues: count,
        packageIssues: count,
        refreshing: false,
        routes:
          step === 1
            ? [row(alex, 'TBA001'), row(casey, 'TBA002')]
            : step === 2
              ? [{ id: casey.id, assignmentAt: 1, stops: [] }]
              : [row(roster(3).drivers[0]!, 'TBA003')],
      } satisfies LiveOverview,
    });
  });
  const map = await openMap(page, dispatch);
  await map.getByRole('button', { name: /^Issues/ }).click();
  await expect(page.getByText('TBA002')).toBeVisible();
  await map.getByRole('button', { name: /^Drivers/ }).click();
  await map.getByRole('button', { name: /^Issues/ }).click();
  await expect(page.getByText('TBA002')).toBeVisible();
  await expect.poll(() => cursors).toEqual([null, 'issues-1']);
  const list = page.getByRole('region', { name: 'Fleet issues' });
  await list.getByText('TBA002').click();
  await expect.poll(() => popups).toEqual([casey.id]);
  await expect(map.getByText('Casey Lee')).toBeVisible();
  // The two drivers have identical stop IDs. A late answer cannot cross assignments.
  await list.getByText('TBA001').click();
  const card = map.getByRole('region', { name: 'Stop 1' });
  await expect(card.getByText('Selected-Alex Gray')).toBeVisible();
  delayed.resolve();
  await expect(card.getByText('Code 1234')).toBeVisible();
  await expect(card.getByText('Selected-Casey Lee')).toHaveCount(0);
  changes[0]!.resolve();
  await expect(page.getByText('TBA002')).toHaveCount(0);
  await expect(page.getByText('TBA001')).toBeVisible();
  await expect.poll(() => popups).toEqual([casey.id, alex.id, alex.id]);
  await expect(card.getByText('1 package').filter({ visible: true })).toBeVisible();
  await expect(card.getByText('Code 1234')).toHaveCount(0);
  changes[1]!.resolve();
  await expect.poll(() => cursors).toEqual([null, 'issues-1', 'issues-1', null]);
  await expect(page.getByText('TBA001')).toHaveCount(0);
  await expect(card).toHaveCount(0);
  pending.resolve();
  await expect(page.getByText('TBA003')).toBeVisible();
});

test('All stops reads just the selected pin, refreshes unchanged pins and keeps a large stop usable', async ({
  page,
  dispatch,
}) => {
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await page.clock.install();
  const alex = driver('Alex Gray', -116.39);
  const fleet: LiveRoutes = {
    fixture: false,
    houseNumbersVersion: null,
    updatedAt: 1,
    cursor: '',
    mapScope: 'today',
    drivers: [alex],
    timezone: 'America/Denver',
    intervalSeconds: 60,
  };
  const stop = {
    id: 'A&B/1',
    number: 7,
    address: 'Example St',
    position: alex.position,
    state: 'left' as const,
    reason: null,
  };
  const reads: string[] = [];
  await page.route('https://tiles.openfreemap.org/**', (r) => r.abort());
  await page.route('**/api/dsp/live-routes', (r) => r.fulfill({ json: fleet }));
  await page.route('**/api/dsp/live-route-stops?*', async (r) => {
    const query = new URL(r.request().url()).searchParams;
    const view = query.get('view')!;
    if (view !== 'drivers') reads.push(view);
    if (view === 'stop') {
      expect(query.get('stop')).toBe(stop.id);
      const count = reads.filter((v) => v === 'stop').length;
      if (count === 3) return r.fulfill({ json: null });
      return r.fulfill({
        json: {
          id: stop.id,
          number: 7,
          state: stop.state,
          updatedAt: 1,
          summary: {
            count: 35,
            locations: 1,
            plannedAt: 1,
            expectedAt: 2,
            executedAt: 1,
            feet: 155,
            animal: false,
          },
          packages: Array.from({ length: 35 }, (_, i) => ({
            tracking: 'TBA-' + (100 + i),
            driverAid: String(100 + i),
            status: i === 0 ? 'delivered' : 'left',
            reason: null,
            location: null,
            notes: [],
            accessCodes: count === 2 ? ['5678'] : [],
            tote: null,
          })),
        } satisfies LiveStopPopup,
      });
    }
    const full = view === 'all' && !query.has('since');
    if (view === 'all' && !full) expect(query.get('since')).toBe('points:same');
    return r.fulfill({
      json: {
        updatedAt: 1,
        cursor: 'same',
        loaded: 1,
        left: 1,
        completed: 0,
        issues: 0,
        packageIssues: 0,
        refreshing: false,
        routes: full ? [{ id: alex.id, assignmentAt: 1, stops: [stop] }] : null,
      } satisfies LiveOverview,
    });
  });
  const map = await openMap(page, dispatch);
  await map.getByRole('button', { name: /^All stops/ }).click();
  await expect(map.getByText('Left 1')).toBeVisible();
  const target = map.locator('.lr-map-target');
  await expect(async () => {
    await target.hover();
    await expect(map.locator('.lr-tip-anchor', { hasText: 'Example St' })).toBeVisible({
      timeout: 300,
    });
  }).toPass({ timeout: 5000 });
  expect(reads).toEqual(['all']);
  await target.click();
  const card = map.getByRole('region', { name: 'Stop 7' });
  await expect(card.getByText('Expected')).toBeVisible();
  // Outstanding work keeps its ETA alongside a completed parcel's scan.
  await expect(card.getByText('155 ft')).toHaveAttribute('data-far', 'true');
  await expect(card.getByText('TBA-134')).not.toBeInViewport();
  await card.getByText('TBA-134').scrollIntoViewIfNeeded();
  await expect(card.getByText('TBA-134')).toBeInViewport();
  const open = card.getByRole('button', { name: 'Open route' });
  await expect(open).toBeInViewport();
  await page.clock.fastForward(16_000);
  await expect(card.getByText('Code 5678')).toHaveCount(1);
  await page.clock.fastForward(16_000);
  await expect(card.getByText('Code 5678')).toHaveCount(0);
  await expect(card.getByText('TBA-134')).toHaveCount(0);
  await expect(open).toBeInViewport();
  await card.getByRole('button', { name: 'Close' }).click();
  await page.clock.fastForward(16_000);
  await expect.poll(() => reads).toEqual(['all', 'stop', 'all', 'stop', 'all', 'stop', 'all']);
});

test('a GPS update keeps the open route, then a failed wait recovers from a reassigned roster', async ({
  page,
  dispatch,
}) => {
  const alex = driver('Alex Gray', -116.39);
  const replacement = { ...alex, name: 'Casey Lee', assignmentAt: 2 };
  let snapshots = 0;
  const details: (string | null)[] = [];
  let refresh!: () => void;
  const nextRoster = new Promise<void>((resolve) => {
    refresh = resolve;
  });
  let loseSignal!: () => void;
  const lost = new Promise<void>((resolve) => {
    loseSignal = resolve;
  });
  const cursors: string[] = [];
  let sendPosition!: () => void;
  const ready = new Promise<void>((resolve) => {
    sendPosition = resolve;
  });
  let disconnect!: () => void;
  const fail = new Promise<void>((resolve) => {
    disconnect = resolve;
  });
  await page.route('https://tiles.openfreemap.org/**', (route) => route.abort());
  await page.route('**/api/dsp/live-routes', (route) => {
    const first = ++snapshots === 1;
    return route.fulfill({
      json: {
        fixture: false,
        houseNumbersVersion: null,
        cursor: first ? '1:0' : '2:0',
        updatedAt: first ? 1 : 2,
        drivers: [first ? alex : replacement],
        timezone: 'America/Denver',
        intervalSeconds: 60,
      } satisfies LiveRoutes,
    });
  });
  await page.route('**/api/dsp/live-routes/*', (route) => {
    const params = new URL(route.request().url()).searchParams;
    details.push(params.get('after'));
    if (params.get('after')) {
      return route.fulfill({
        json: {
          id: alex.id,
          cursor: 'fresh',
          base: 'wrong',
          count: 0,
          changes: [],
          estimates: [],
          updatedAt: 2,
        } satisfies LiveRoutePatch,
      });
    }
    return route.fulfill({
      json: { cursor: 'detail', id: alex.id, updatedAt: 1, stops: [] } satisfies LiveRouteDetail,
    });
  });
  await page.route('**/api/dsp/live-route-updates?*', async (route) => {
    const cursor = new URL(route.request().url()).searchParams.get('after')!;
    cursors.push(cursor);
    if (cursor === '1:0') {
      await ready;
      await route.fulfill({
        json: {
          cursor: '1:1',
          fleet: null,
          positions: [{ id: alex.id, position: alex.position, positionAt: Date.now() }],
        } satisfies LiveUpdates,
      });
    } else if (cursor === '1:1') {
      await lost;
      await route.fulfill({
        json: {
          cursor: '1:2',
          fleet: null,
          positions: [
            {
              id: alex.id,
              position: null,
              lastKnown: alex.position!,
              positionAt: Date.now() - 600_000,
            },
          ],
        } satisfies LiveUpdates,
      });
    } else if (cursor === '1:2') {
      await nextRoster;
      await route.fulfill({
        json: {
          cursor: '2:1',
          positions: [],
          fleet: {
            fixture: false,
            houseNumbersVersion: null,
            cursor: '2:1',
            updatedAt: 2,
            drivers: [alex],
            timezone: 'America/Denver',
            intervalSeconds: 60,
          },
        } satisfies LiveUpdates,
      });
    } else {
      await fail;
      await route.fulfill({ status: 503, json: { error: 'unavailable' } });
    }
  });
  await openMap(page, dispatch);
  await page.getByRole('button', { name: /Alex Gray/ }).click();
  await expect.poll(() => details).toEqual([null]);
  sendPosition();
  await expect(page.getByRole('region', { name: 'Driver stops' }).getByText(/^GPS /)).toBeVisible();
  await expect.poll(() => cursors).toEqual(['1:0', '1:1']);
  loseSignal();
  await expect(
    page.getByRole('region', { name: 'Driver stops' }).getByText(/^Last seen /),
  ).toBeVisible();
  expect(snapshots).toBe(1);
  expect(details).toEqual([null]);
  refresh();
  await expect.poll(() => details).toEqual([null, 'detail', null]);
  disconnect();
  await expect(page.getByRole('button', { name: /Casey Lee/ })).toBeVisible();
  expect(snapshots).toBe(2);
  expect(details).toEqual([null, 'detail', null]);
  await expect(page.getByText(/^(GPS|Last seen) /)).toHaveCount(0);
});

test('an empty map fits the first positions and keeps the chosen zoom across an empty poll', async ({
  page,
  dispatch,
}) => {
  await page.emulateMedia({ reducedMotion: 'reduce' });
  const fleet: LiveRoutes = {
    fixture: false,
    houseNumbersVersion: '0123456789abcdef',
    cursor: '',
    updatedAt: null,
    drivers: [],
    timezone: 'America/Denver',
    intervalSeconds: 60,
  };
  await page.route('**/api/dsp/live-routes', (route) => route.fulfill({ json: fleet }));
  // Exercise the live camera without making any external requests.
  const tiles = new Set<string>();
  await page.route('https://tiles.openfreemap.org/**', (route) => {
    const url = route.request().url();
    const headers = { 'access-control-allow-origin': '*' };
    if (url.endsWith('/planet')) {
      return route.fulfill({
        headers,
        json: { tiles: [url + '/test/{z}/{x}/{y}.pbf'] } satisfies Pick<
          VectorSourceSpecification,
          'tiles'
        >,
      });
    }
    tiles.add(url.split('/test/')[1]!);
    return route.fulfill({ headers, body: Buffer.alloc(0) });
  });
  const numbers = '**/map-tiles/house-numbers/**';
  let requests = 0;
  await page.route(numbers, (route) => {
    requests++;
    return route.fulfill({ status: 503 });
  });
  const map = await openMap(page, dispatch);
  const empty = page.getByRole('region', { name: 'Drivers' }).getByText('No live routes');
  await expect(map).toBeVisible();
  await expect(empty).toBeVisible();
  await expect(page.getByRole('searchbox', { name: 'Search drivers' })).toBeVisible();
  await expect(map.getByRole('button', { name: 'Ahead 0' })).toBeVisible();
  // The overview covers both coasts at a closer zoom than the whole world.
  const covers = (lonLat: [number, number]) =>
    [3, 4, 5].some((zoom) => tiles.has(tileAt(lonLat, zoom)));
  await expect.poll(() => covers([-122.33, 47.61]) && covers([-71.06, 42.36])).toBe(true);
  const alex = driver('Alex Gray', -116.39);
  const drivers = [alex, driver('Casey Lee', -116.38)];
  async function refresh(rows: LiveDriver[]) {
    fleet.drivers = rows;
    await page.evaluate(() => document.dispatchEvent(new Event('visibilitychange')));
  }
  const fleetList = page.getByRole('region', { name: 'Drivers' });
  const openAlex = fleetList.getByRole('button', { name: /Alex Gray/ });
  const openCasey = fleetList.getByRole('button', { name: /Casey Lee/ });
  const tip = (name: RegExp) => map.locator('.lr-tip-anchor', { hasText: name });
  const pinBox = async (row: ReturnType<Page['locator']>, name: RegExp) => {
    await row.hover();
    const anchor = tip(name);
    await expect(anchor).toBeAttached();
    return (await anchor.boundingBox())!;
  };
  const separation = async () => {
    const a = await pinBox(openAlex, /Alex Gray/);
    const b = await pinBox(openCasey, /Casey Lee/);
    return b.x - a.x;
  };
  // A route can already have mapped stops before the first driver reports a position.
  await page.route('**/api/dsp/live-routes/*', (route) =>
    route.fulfill({
      json: {
        id: alex.id,
        cursor: 'detail',
        updatedAt: null,
        stops: [
          {
            id: 'stop',
            number: 2,
            address: '200 Example St',
            position: alex.position,
            expectedAt: null,
            plannedAt: null,
            packages: [
              {
                id: 'parcel',
                status: 'left',
                tracking: null,
                addressId: null,
                address: '200 Example St',
                plannedPosition: null,
                driverAid: '101',
                tote: 'Yellow 427',
                notes: [],
                accessCodes: [],
                animal: false,
                detailsLoaded: true,
                reason: null,
                startAt: null,
                endAt: null,
                executedAt: null,
                position: null,
                task: 'Delivery',
              },
            ],
          },
        ],
      } satisfies LiveRouteDetail,
    }),
  );
  await refresh([{ ...alex, position: null }]);
  await openAlex.click();
  const stopRow = page
    .getByRole('region', { name: 'Driver stops' })
    .getByRole('button', { name: /^2 / });
  const back = map.getByRole('button', { name: 'All drivers' });
  await stopRow.hover();
  await expect(tip(/^2 ·/)).toBeInViewport();
  await back.click();
  await expect(tip(/^2 ·/)).toHaveCount(0);
  // Freeze the first animated fit, then interrupt it by opening the driver.
  // Returning should restore the destination, not the frame we interrupted.
  await page.clock.setFixedTime(new Date());
  await page.emulateMedia({ reducedMotion: 'no-preference' });
  await refresh(drivers);
  await openAlex.hover();
  await expect(tip(/Alex Gray/)).toBeAttached();
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await openAlex.click();
  await stopRow.hover();
  await expect(tip(/^2 ·/)).toBeInViewport();
  await back.click();
  await openAlex.hover();
  await expect(tip(/Alex Gray/)).toBeInViewport();
  await openCasey.hover();
  await expect(tip(/Casey Lee/)).toBeInViewport();
  await expect.poll(separation).toBeGreaterThan((await map.boundingBox())!.width / 2);
  const fitted = await separation();
  await map.getByRole('button', { name: 'Zoom out' }).click();
  await expect.poll(separation).toBeLessThan(fitted * 0.75);
  const zoomed = await pinBox(openAlex, /Alex Gray/);
  await refresh([]);
  await expect(empty).toBeVisible();
  await expect(map.locator('.lr-tip-anchor')).toHaveCount(0);
  await expect(map).toBeVisible();
  await refresh(drivers);
  await expect.poll(() => pinBox(openAlex, /Alex Gray/)).toEqual(zoomed);
  // No house tiles for the overview, fit, or live refresh. A failed street-level
  // layer must leave the map usable and never send session or page information.
  expect(requests).toBe(0);
  const tile = page.waitForResponse(numbers);
  for (let i = 0; i < 5; i++) await map.getByRole('button', { name: 'Zoom in' }).click();
  const response = await tile;
  expect(response.url()).toMatch(/\/house-numbers\/0123456789abcdef\/16\/\d+\/\d+\.mvt$/);
  const headers = await response.request().allHeaders();
  expect(headers.cookie).toBeUndefined();
  expect(headers.referer).toBeUndefined();
  await openAlex.click();
  await expect(stopRow).toBeVisible();
  await expect(map.getByRole('button', { name: 'Reload map' })).toHaveCount(0);
});

async function stopCenter(
  list: ReturnType<Page['getByRole']>,
  map: ReturnType<Page['getByRole']>,
  num: number,
  { scroll = false } = {},
) {
  const row = list.getByRole('button', { name: new RegExp(`^${num} `) });
  if (scroll) {
    // A long jump recycles rows under a stationary pointer. Leave the scrolling
    // list first, then enter the target once it is in view to open its tooltip.
    await list.getByRole('searchbox', { name: 'Search stops' }).hover();
    await row.scrollIntoViewIfNeeded();
    await expect(row).toBeInViewport();
  }
  await row.hover();
  const box = (await map
    .locator('.lr-tip-anchor', { hasText: new RegExp(`^${num} ·`) })
    .boundingBox())!;
  return { x: box.x + box.width / 2, y: box.y + box.height / 2 };
}

test('fleet views use the shared stop index and open only the chosen issue', async ({
  page,
  dispatch,
}) => {
  const detailReads: string[] = [];
  page.on('request', (request) => {
    if (/\/api\/dsp\/live-routes\/[^/]+$/.test(new URL(request.url()).pathname))
      detailReads.push(request.url());
  });
  const map = await openMap(page, dispatch);
  const tabs = map.getByRole('group', { name: 'Map view' });
  await expect(tabs.getByRole('button', { name: /Drivers.*74/ })).toHaveAttribute(
    'aria-pressed',
    'true',
  );
  await tabs.getByRole('button', { name: /All stops.*11\d{3}/ }).click();
  await expect(map.getByText('Left', { exact: false })).toBeVisible();
  await tabs.getByRole('button', { name: /Issues.*259/ }).click();
  const issues = page.getByRole('region', { name: 'Fleet issues' });
  // Count unique, reachable list entries across scroll windows, including the last
  // one. Checking the legend alone would miss dropped rows or a short scrollbar.
  const checkRows = async (count: number) => {
    await expect(map.getByText('Issue stops ' + count, { exact: true })).toBeVisible();
    const scroller = issues.locator('.lr-scroll');
    const rows = issues.getByRole('button', { name: /CX\d+/ });
    await expect(rows.first()).toBeVisible();
    const observed = await scroller.evaluate(async (list) => {
      const keys = new Set<string>();
      let mounted = 0;
      const move = async (top: number) => {
        if (list.scrollTop !== top) {
          await new Promise<void>((resolve) => {
            list.addEventListener('scroll', () => resolve(), { once: true });
            list.scrollTop = top;
          });
        }
        // A scroll may reach us before React commits the next window. Wait
        // until every visible spacer has been replaced by real issue rows.
        const ready = () => {
          const view = list.getBoundingClientRect();
          return !Array.from(list.querySelectorAll(':scope > [aria-hidden]')).some((gap) => {
            const box = gap.getBoundingClientRect();
            return box.top < view.bottom && box.bottom > view.top;
          });
        };
        if (ready()) return;
        await new Promise<void>((resolve) => {
          const observer = new MutationObserver(() => {
            if (!ready()) return;
            observer.disconnect();
            resolve();
          });
          observer.observe(list, { childList: true, attributes: true, subtree: true });
        });
      };
      await move(0);
      for (let i = 0; i < 120; i++) {
        const current = list.querySelectorAll<HTMLElement>('button[data-row]');
        mounted = Math.max(mounted, current.length);
        for (const r of current) if (/CX\d+/.test(r.innerText)) keys.add(r.dataset.row!);
        if (list.scrollTop + list.clientHeight >= list.scrollHeight - 1) break;
        await move(list.scrollTop + Math.max(list.clientHeight, 400));
      }
      await move(0);
      return { size: keys.size, mounted };
    });
    expect(observed.size).toBe(count);
    expect(observed.mounted).toBeLessThan(count);
  };
  await checkRows(222);
  const firstIssue = issues.locator('button[data-row]').first();
  await firstIssue.focus();
  await page.keyboard.press('Tab');
  await expect(issues.locator('button[data-row]').nth(1)).toBeFocused();
  await page.keyboard.press('Shift+Tab');
  await expect(firstIssue).toBeFocused();
  const categories = issues.getByRole('group', { name: 'Package status' });
  const reasons = map.getByRole('group', { name: 'Issue reasons' });
  const access = reasons.getByRole('button', { name: /^UTA.*74/ });
  await expect(access).toBeVisible();
  await issues.getByRole('searchbox').fill('Unable to access');
  await checkRows(74);
  await issues.getByRole('searchbox').clear();
  await access.click();
  const mixed = issues.getByRole('button', { name: /CX101/ });
  await expect(mixed).toContainText('TBA550000009062');
  await expect(mixed).not.toContainText('TBA550000009063');
  // Both packages at this address match, but still share one pin and one list entry.
  await reasons.getByRole('button', { name: /^Missing.*37/ }).click();
  await expect(mixed).toContainText('TBA550000009063');
  await expect(map.getByText('Packages 111', { exact: true })).toBeVisible();
  await expect(map.getByText('Issue stops 74', { exact: true })).toBeVisible();
  await checkRows(74);
  await categories.getByRole('button', { name: /Missing.*37/ }).click();
  await expect(reasons.getByRole('button', { name: /^UTA.*0/ })).toHaveAttribute(
    'aria-pressed',
    'true',
  );
  await reasons.getByRole('button', { name: /^All.*37/ }).click();
  await checkRows(37);
  await expect(map.getByText('Packages 37', { exact: true })).toBeVisible();
  await issues.getByRole('searchbox').fill('TBA550000009063');
  const missing = issues.getByRole('button', { name: /CX101/ });
  await expect(missing).toContainText('TBA550000009063');
  await expect(missing).not.toContainText('TBA550000009062');
  await categories.getByRole('button', { name: /^All/ }).click();
  await issues.getByRole('searchbox').fill('CX101');
  const pins = issues.getByRole('button', { name: /CX101/ });
  await expect(pins).toHaveCount(3);
  await expect(pins.nth(1)).toContainText('TBA550000009062');
  await expect(pins.nth(1)).toContainText('TBA550000009063');
  await pins.first().click();
  const popup = map.getByRole('region', { name: 'Stop 40' });
  await expect(popup.getByText(/CX101/)).toBeVisible();
  await expect(popup.getByText('Animal present')).toBeVisible();
  await expect(popup.getByText('TBA550000007880')).toBeVisible();
  await expect(popup.getByText(/ft$/)).toHaveAttribute('data-far', 'true');
  await pins.nth(1).click();
  const multi = map.getByRole('region', { name: 'Stop 46' });
  await expect(multi.getByText('Code *1940#')).toHaveCount(1);
  await expect(multi.getByText('TBA550000009063')).toBeVisible();
  await expect(popup).toHaveCount(0);
  await pins.first().click();
  expect(detailReads).toEqual([]);
  await map.getByRole('button', { name: 'Open route' }).click();
  const route = page.getByRole('region', { name: 'Driver stops' });
  await expect(route.getByRole('heading', { name: 'Stop 40', exact: true })).toBeInViewport();
  await map.getByRole('button', { name: 'Issues', exact: true }).click();
  await expect(pins).toHaveCount(3);
  await issues.getByRole('searchbox').clear();
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await page.setViewportSize({ width: 390, height: 884 });
  const issue = issues.getByRole('button', { name: /TBA550000009062/ });
  await issue.click();
  await expect(multi.getByText('TBA550000009062')).toBeHidden();
  await expect(multi.getByText('Code *1940#')).toBeInViewport({ ratio: 1 });
  await expect(multi.getByRole('button', { name: 'Open route' })).toBeInViewport();
  const top = (await multi.boundingBox())!.y;
  const controls = (await tabs.boundingBox())!;
  // Closing restores the hover tooltip at the same geographic position.
  await multi.getByRole('button', { name: 'Close' }).click();
  await issue.hover();
  const pin = map.locator('.lr-tip-anchor', { hasText: '722 E Woodbury' });
  await expect(pin).toBeVisible();
  const bubble = (await pin.boundingBox())!;
  expect(bubble.y).toBeGreaterThan(controls.y + controls.height);
  expect(bubble.y + bubble.height).toBeLessThan(top);
  await page.setViewportSize({ width: 320, height: 568 });
  await issues.getByRole('button', { name: /TBA550000007880/ }).click();
  await expect(popup.getByText('Animal present')).toBeInViewport({ ratio: 1 });
  await expect(popup.getByText(/ft$/)).toBeInViewport({ ratio: 1 });
  await expect(popup.getByRole('button', { name: 'Open route' })).toBeInViewport({ ratio: 1 });
  expect(await popup.evaluate((el) => el.getBoundingClientRect().bottom)).toBeLessThanOrEqual(
    (await map.locator('.lr-credit').boundingBox())!.y,
  );
  await popup.getByRole('button', { name: 'Close' }).click();
  await page.setViewportSize({ width: 568, height: 320 });
  await issue.click();
  await expect(multi.getByText('Code *1940#')).toBeInViewport({ ratio: 1 });
  await expect(multi.getByRole('button', { name: 'Open route' })).toBeInViewport({ ratio: 1 });
  const landscape = (await multi.boundingBox())!;
  expect(landscape.x + landscape.width).toBeLessThan((await tabs.boundingBox())!.x);
  await multi.getByRole('button', { name: 'Close' }).click();
  await page.setViewportSize({ width: 390, height: 844 });
  await reasons.getByRole('button', { name: 'More reasons' }).click();
  await reasons.getByRole('button', { name: /No secure location/i }).click();
  await page.keyboard.press('Escape');
  await expect(issues.getByRole('button', { name: /CX\d+/ })).toHaveCount(15);
  await expect(issues.getByRole('button', { name: /No secure location/i })).toHaveCount(15);
  await reasons.getByRole('button', { name: /^All/ }).click();
  await checkRows(222);
  await tabs.getByRole('button', { name: /Drivers/ }).click();
  await expect(page.getByRole('region', { name: 'Drivers' })).toBeVisible();
  await expect(map.getByRole('button', { name: 'Reload map' })).toHaveCount(0);
});

test('the fleet map opens a route and shows issue packages in the linked list', async ({
  page,
  dispatch,
}) => {
  await page.emulateMedia({ reducedMotion: 'reduce' });
  const map = await openMap(page, dispatch);
  const fleetList = page.getByRole('region', { name: 'Drivers' });
  await fleetList.getByRole('button', { name: 'Sort drivers' }).click();
  await fleetList.getByRole('menuitemradio', { name: 'CX' }).click();
  await expect(fleetList.locator('.lr-driver').first()).toContainText('CX101');
  const devonRow = fleetList.getByRole('button', { name: /Devon Whitaker/ });
  const tip = (name: RegExp) => map.locator('.lr-tip-anchor', { hasText: name });
  const priya = fleetList.getByRole('button', { name: /CX102/ });
  await expect(priya).toContainText('Last seen');
  await priya.hover();
  await expect(tip(/Priya Raman/)).toContainText('Last seen 12m ago');
  await devonRow.hover();
  const devonPin = tip(/Devon Whitaker/);
  await expect(devonPin).toBeVisible();
  await expect(devonPin).toHaveCSS('width', '30px');
  await page.getByRole('button', { name: 'Full screen', exact: true }).click();
  await expect(page.getByRole('button', { name: 'Exit full screen' })).toBeVisible();
  await devonRow.hover();
  const devonBox = (await devonPin.boundingBox())!;
  // Click directly on the WebGL canvas dot to open the driver's stops.
  await page.mouse.click(devonBox.x + devonBox.width / 2, devonBox.y + devonBox.height / 2);
  const list = page.getByRole('region', { name: 'Driver stops' });
  const stopSearch = list.getByRole('searchbox', { name: 'Search stops' });
  const allTab = list.getByRole('button', { name: /^All / });
  await expect(allTab).toHaveAttribute('aria-pressed', 'true');
  // Opening a driver defaults to All scrolled straight to their current stop.
  await expect(list.getByRole('button', { name: /^103 / })).toBeInViewport();
  await list.getByRole('button', { name: /^103 / }).click();
  const back = list.getByRole('button', { name: 'All stops' });
  await expect(list.getByRole('heading', { name: 'Stop 103' })).toBeInViewport();
  await expect(tip(/^103 ·/)).toBeVisible();
  await expect(list.getByText('Green 3318').first()).toBeVisible();
  await expect(list.getByText('Picked up')).toHaveCount(0);
  await expect(map.getByText(/^Actual · /)).toHaveCount(0);
  await list.getByRole('button', { name: 'Next stop' }).click();
  await expect(tip(/^104 ·/)).toBeVisible();
  await expect(list.getByRole('region', { name: /^Location / })).toHaveCount(11);
  await expect(list.getByText(/Northside Learning Center/)).toHaveCount(1);
  await expect(list.getByText(/^TBA/)).toHaveCount(35);
  const last = list.getByRole('region', { name: 'Location 11' });
  const firstPackage = list.getByText('TBA550000020488');
  const firstPin = map.getByRole('button', { name: /Planned location 1:/ });
  const lastPin = map.getByRole('button', { name: /Planned location 11:/ });
  // Zoom in to show all location pins. Use the keyboard where the pins overlap.
  for (let i = 0; i < 5; i++) await map.getByRole('button', { name: 'Zoom in' }).click();
  await firstPackage.click();
  await expect(firstPin).toHaveAttribute('data-hot', 'true');
  await lastPin.press('Enter');
  await expect(last).toBeInViewport();
  await firstPin.press('Enter');
  await expect(firstPackage).toBeInViewport();
  await expect(list.locator('[aria-current=true]')).toHaveCount(0);
  await map.getByRole('button', { name: 'Fit map' }).click();
  await list.getByRole('combobox', { name: 'Jump to location' }).selectOption({ index: 11 });
  await expect(last).toBeInViewport();
  await last.getByRole('button', { name: /Location 11/ }).click();
  await expect(last.getByText('TBA550000020522')).toBeInViewport();
  await expect(lastPin).toHaveAttribute('data-hot', 'true');
  const find = list.getByRole('searchbox', { name: 'Find package' });
  const match = list.locator('[aria-current=true]');
  await find.fill('412');
  await expect(match).toContainText('TBA550000020488');
  await expect(match).toBeInViewport();
  await find.fill('Black 109');
  await expect(match).toContainText('TBA550000020493');
  await find.press('Enter');
  await expect(match).toContainText('TBA550000020494');
  await find.fill('TBA550000020522');
  await expect(match).toBeInViewport();
  await expect(list.getByText(/^TBA/)).toHaveCount(1);
  await expect(last.getByText('TBA550000020522')).toBeInViewport();
  // Jumping outside the search restores the list and selects the original map number.
  await list.getByRole('combobox', { name: 'Jump to location' }).selectOption({ index: 1 });
  await expect(find).toHaveValue('');
  await expect(firstPin).toHaveAttribute('data-hot', 'true');
  await expect(list.getByText(/^TBA/)).toHaveCount(35);
  await expect(firstPackage).toBeInViewport();
  await find.fill('TBA550000020522');
  await list.getByRole('button', { name: 'Previous stop' }).click();
  await expect(find).toHaveValue('');
  await expect(list.getByText('Green 3318').first()).toBeInViewport();
  await expect(tip(/^103 ·/)).toBeVisible();
  await back.click();
  await expect(allTab).toHaveAttribute('aria-pressed', 'true');
  await expect(list.getByRole('button', { name: /^103 / })).toBeFocused();
  await stopSearch.fill('#42');
  await list.getByRole('button', { name: /^42 / }).click();
  await expect(list.getByRole('region', { name: 'Location 1', exact: true })).toContainText(
    'Code #4482',
  );
  await expect(list.getByRole('region', { name: 'Location 2', exact: true })).toContainText(
    'Call at intercom',
  );
  await expect(list.getByRole('button', { name: 'Next stop' })).toBeDisabled();
  await back.click();
  await expect(stopSearch).toHaveValue('#42');
  await stopSearch.fill('#39');
  await list.getByRole('button', { name: /^39 / }).click();
  await expect(map.getByText('Planned', { exact: true })).toBeVisible();
  await expect(map.getByText(/^Actual · /).first()).toBeVisible();
  await map.getByRole('button', { name: 'Fit map' }).click();
  await back.click();
  await stopSearch.fill('#40');
  let issuePoint = { x: NaN, y: NaN };
  await expect
    .poll(async () => {
      const next = await stopCenter(list, map, 40);
      const settled =
        Math.abs(next.x - issuePoint.x) < 0.5 && Math.abs(next.y - issuePoint.y) < 0.5;
      issuePoint = next;
      return settled;
    })
    .toBe(true);
  await list.getByRole('button', { name: /^Left / }).click();
  // Click directly on the WebGL canvas stop dot to open Issues in the linked list.
  await page.mouse.click(issuePoint.x, issuePoint.y);
  await expect(map.getByText('Planned', { exact: true })).toHaveCount(0);
  await expect(map.getByText(/^Actual · /)).toHaveCount(0);
  await expect(list.getByText('Customer unavailable')).toBeVisible();
  await expect(list.getByText('Animal present')).toBeVisible();
  await expect(list.getByText(/^TBA/)).toHaveCount(2);
  await expect(list.getByText(/^TBA/).first()).toBeVisible();
  const statuses = list.getByRole('group', { name: 'Package status' });
  await statuses.getByRole('button', { name: 'Issues 1' }).click();
  await expect(list.getByText(/^TBA/)).toHaveCount(1);
  await expect(list.getByText(/^TBA/)).toBeVisible();
  await expect(list.getByText('Customer unavailable')).toBeVisible();
  await statuses.getByRole('button', { name: 'Delivered 1' }).click();
  await expect(list.getByText('Customer unavailable')).toHaveCount(0);
  await expect(list.getByText(/^TBA/)).toHaveCount(1);
  await expect(list.getByText(/^TBA/)).toBeVisible();
  await back.click();
  await expect(list.getByRole('button', { name: /Issues/ })).toHaveAttribute(
    'aria-pressed',
    'true',
  );
  await expect(list.getByRole('button', { name: /^40 .*CU/ })).toBeVisible();
  await page.getByRole('button', { name: 'Exit full screen' }).click();
  await expect(page.getByRole('button', { name: 'Full screen', exact: true })).toBeVisible();
});

test.describe('opening a saved route', () => {
  test.use({ hasTouch: true });
  test(
    'a driver click takes over the early read and frames deliveries without the distant van or pickup',
    checkOpening,
  );
});

async function checkOpening({ page, dispatch }: { page: Page; dispatch: Dispatch }) {
  await page.emulateMedia({ reducedMotion: 'reduce' });
  const alex = driver('Alex Gray', -116.6);
  const pickup = { latitude: 43.62, longitude: -116.1 };
  // Both frames span enough ground to fit by width below the zoom cap.
  // Offset number ten so its pin is independently clickable on the way back.
  const position = (i: number) =>
    i === 137 ? pickup : { latitude: i === 9 ? 43.622 : 43.62, longitude: -116.39 + i * 0.0002 };
  let pickupFailed = false;
  const fleet: LiveRoutes = {
    fixture: false,
    mapScope: 'fixture-projection',
    houseNumbersVersion: null,
    cursor: '',
    updatedAt: 1,
    drivers: [alex],
    timezone: 'America/Denver',
    intervalSeconds: 60,
  };
  await page.route('https://tiles.openfreemap.org/**', (route) => route.abort());
  await page.route('**/api/dsp/live-routes', (route) => route.fulfill({ json: fleet }));
  let release!: () => void;
  const holdDetails = () =>
    new Promise<void>((resolve) => {
      release = resolve;
    });
  let wait = holdDetails();
  const reads: string[] = [];
  await page.route('**/api/dsp/live-routes/*', async (route) => {
    reads.push(new URL(route.request().url()).search);
    await wait;
    await route.fulfill({
      json: {
        id: alex.id,
        cursor: 'detail',
        updatedAt: 1,
        stops: Array.from({ length: 138 }, (_, i) => ({
          id: String(i),
          number: i + 1,
          address: 'Example St',
          plannedAt: null,
          expectedAt: null,
          position: position(i),
          packages: [
            {
              id: String(i),
              tracking: null,
              addressId: null,
              address: null,
              plannedPosition: null,
              driverAid: null,
              tote: null,
              notes: [],
              accessCodes: [],
              animal: false,
              detailsLoaded: true,
              status: i !== 137 ? 'picked_up' : pickupFailed ? 'issue' : 'left',
              task: i === 137 ? 'PICK_UP' : 'DROP_OFF',
              reason: null,
              startAt: null,
              endAt: null,
              executedAt: null,
              position: alex.position,
            },
          ],
        })),
      } satisfies LiveRouteDetail,
    });
  });
  await page.route('**/api/dsp/live-route-stops?*', (route) => {
    const q = new URL(route.request().url()).searchParams;
    if (q.get('view') === 'route') {
      expect(q.get('assignment')).toBe('1');
      expect(q.get('scope')).toBe(fleet.mapScope);
      return route.fulfill({
        json: {
          id: alex.id,
          assignmentAt: alex.assignmentAt,
          // The saved route has only the first half of the eventual delivery area.
          stops: [0, 68, 137].map((i) => ({
            id: String(i),
            number: i + 1,
            state: 'left',
            reason: null,
            address: 'Example St',
            pickup: i === 137 || undefined,
            position: position(i),
          })),
        } satisfies LiveMapRoute,
      });
    }
    return route.fulfill({
      json: {
        updatedAt: 1,
        cursor: pickupFailed ? 'updated' : 'empty',
        loaded: pickupFailed ? 1 : 0,
        left: pickupFailed ? 137 : 0,
        completed: 0,
        issues: pickupFailed ? 1 : 0,
        packageIssues: pickupFailed ? 1 : 0,
        refreshing: false,
        routes: pickupFailed
          ? [
              {
                id: alex.id,
                assignmentAt: alex.assignmentAt,
                stops: [
                  {
                    id: '137',
                    number: 138,
                    address: 'Example St',
                    position: pickup,
                    state: 'issue',
                    reason: 'PICKUP_FAILED',
                    exceptions: [{ kind: 'pickupFailed', tracking: null, reason: 'PICKUP_FAILED' }],
                  },
                ],
              },
            ]
          : [],
      } satisfies LiveOverview,
    });
  });
  const map = await openMap(page, dispatch);
  const views = map.getByRole('group', { name: 'Map view' });
  await views.getByRole('button', { name: /All stops/ }).click();
  await expect(map.getByText('0 of 1 routes')).toBeVisible();
  await views.getByRole('button', { name: /Issues/ }).click();
  await expect(map.getByText('0 of 1 routes')).toBeVisible();
  await views.getByRole('button', { name: /Drivers/ }).click();
  expect(reads).toEqual([]);
  const row = page.getByRole('button', { name: /Alex Gray/ });
  await row.hover();
  await expect.poll(() => reads).toEqual(['?assignment=1']);
  await row.click();
  const list = page.getByRole('region', { name: 'Driver stops' });
  await expect(list).toBeVisible();
  // Cached geometry should already be hit-testable while detail is blocked.
  const bounds = (await map.boundingBox())!;
  const top = (await map.locator('.lr-map-top').boundingBox())!;
  const pinX = bounds.x + 54;
  const pinY = (top.y + top.height + 24 + bounds.y + bounds.height - 54) / 2;
  const hoverSavedPin = () =>
    expect(async () => {
      await page.mouse.move(bounds.x + bounds.width / 2, bounds.y + 15);
      await page.mouse.move(pinX, pinY);
      await expect(map.locator('.lr-tip-anchor', { hasText: /^1 ·/ })).toBeVisible({
        timeout: 500,
      });
    }).toPass({ timeout: 5000 });
  await hoverSavedPin();
  await page.mouse.down();
  await page.mouse.up();
  release();
  await expect(list.getByRole('heading', { name: 'Stop 1', exact: true })).toBeInViewport();
  await list.getByRole('button', { name: 'All stops' }).click();
  await expect(list.getByRole('button', { name: 'Left 138' })).toBeVisible();
  await expect(list.getByRole('button', { name: 'Done 0' })).toBeVisible();
  expect(reads).toEqual(['?assignment=1']);
  const center = (num: number) => stopCenter(list, map, num, { scroll: true });
  const span = async () => (await center(137)).x - (await center(1)).x;
  const width = (await map.boundingBox())!.width;
  await expect.poll(span).toBeGreaterThan(width / 2);
  await expect(map.locator('.lr-tip-anchor', { hasText: /^1 ·/ })).toBeInViewport();
  const earlier = await center(10);
  await center(137);
  await expect(map.locator('.lr-tip-anchor', { hasText: /^137 ·/ })).toBeInViewport();
  // Selecting a distant marker must leave its row in view on return even if it was unmounted.
  const tenth = list.getByRole('button', { name: /^10 / });
  await expect(tenth).toHaveCount(0);
  await page.emulateMedia({ reducedMotion: 'no-preference' });
  await page.mouse.click(earlier.x, earlier.y);
  await expect(list.getByRole('heading', { name: 'Stop 10', exact: true })).toBeInViewport();
  await list.getByRole('button', { name: 'All stops' }).click();
  await expect(tenth).toBeInViewport({ ratio: 0.95 });
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await map.getByRole('button', { name: 'Fit map' }).click();
  await expect.poll(span).toBeLessThan(width / 10);
  await center(138);
  await expect(map.locator('.lr-tip-anchor', { hasText: /^138 ·/ })).toBeInViewport();

  const reopen = async () => {
    await map.getByRole('button', { name: 'All drivers' }).click();
    wait = holdDetails();
    await row.click();
    await hoverSavedPin();
  };
  // A tap selects the saved pin without taking over the camera. The newly
  // reported far end of the delivery area must still come into view.
  await reopen();
  await page.touchscreen.tap(pinX, pinY);
  release();
  await expect(list.getByRole('heading', { name: 'Stop 1', exact: true })).toBeInViewport();
  await list.getByRole('button', { name: 'All stops' }).click();
  await center(137);
  await expect(map.locator('.lr-tip-anchor', { hasText: /^137 ·/ })).toBeInViewport();

  // A dispatcher who changes zoom while details are pending owns the camera.
  pickupFailed = true;
  await reopen();
  const zoomOut = map.getByRole('button', { name: 'Zoom out' });
  await zoomOut.click();
  await zoomOut.click();
  release();
  await expect(list.getByRole('button', { name: 'Left 137' })).toBeVisible();
  await expect.poll(span).toBeLessThan(width * 0.55);
  await expect.poll(span).toBeGreaterThan(width * 0.3);
  await map.getByRole('button', { name: 'All drivers' }).click();
  await views.getByRole('button', { name: /Issues/ }).click();
  // The same pickup is now an issue. Move it below the viewport, in the
  // column to the right of the card. Selection should bring it back.
  const issues = page.getByRole('region', { name: 'Fleet issues' });
  const issue = issues.getByRole('button', { name: /^138 / });
  const pin = map.locator('.lr-tip-anchor', { hasText: /^138 ·/ });
  await issue.hover();
  await expect(pin).toBeInViewport();
  const box = (await map.boundingBox())!;
  const x = box.x + box.width * 0.8;
  await page.mouse.move(x, box.y + box.height * 0.18);
  await page.mouse.down();
  await page.mouse.move(x, box.y + box.height * 0.9, { steps: 16 });
  await page.mouse.up();
  await issue.hover();
  await expect(pin).toBeAttached();
  await expect(pin).not.toBeInViewport();
  await issue.click();
  await map.getByRole('button', { name: 'Close', exact: true }).click();
  await issue.hover();
  await expect(pin).toBeInViewport();

  // Opening that exact stop should include both it and the delivery area.
  await issue.click();
  await map.getByRole('button', { name: 'Open route' }).click();
  await expect(list.getByRole('heading', { name: 'Stop 138' })).toBeInViewport();
  await expect(pin).toBeInViewport();
  await list.getByRole('button', { name: 'All stops' }).click();
  await center(1);
  await expect(map.locator('.lr-tip-anchor', { hasText: /^1 ·/ })).toBeInViewport();
}

test('the route map keeps same-building stops aligned across resizes, zooms and a cancelled drag', async ({
  page,
  dispatch,
}) => {
  await page.emulateMedia({ reducedMotion: 'reduce' });
  const map = await openMap(page, dispatch);
  const fleetList = page.getByRole('region', { name: 'Drivers' });
  const devonRow = fleetList.getByRole('button', { name: /Devon Whitaker/ });
  const devonPin = map.locator('.lr-tip-anchor', { hasText: /Devon Whitaker/ });
  await devonRow.click();
  const list = page.getByRole('region', { name: 'Driver stops' });
  const stopSearch = list.getByRole('searchbox', { name: 'Search stops' });
  // Both deliveries go to the same building. A pan, zoom or resize must never fan them out.
  await stopSearch.fill('#40');
  const sharedStreet = (await list
    .getByRole('button', { name: /^40 / })
    .locator('b')
    .textContent())!
    .replace(/ \(\+\d+\)$/, '')
    .replace(/^\d+\s+/, '')
    .trim();
  await stopSearch.fill(sharedStreet);
  const aligned = async () => {
    const a = await stopCenter(list, map, 40);
    const b = await stopCenter(list, map, 41);
    return Math.abs(a.x - b.x) < 0.1 && Math.abs(a.y - b.y) < 0.1;
  };
  await expect.poll(aligned).toBe(true);
  let seed = 6721;
  for (let i = 0; i < 5; i++) {
    seed = (seed * 16807) % 2147483647;
    await page.setViewportSize({ width: 360 + (seed % 1120), height: 760 + (seed % 225) });
    await map.getByRole('button', { name: i % 2 ? 'Zoom out' : 'Zoom in' }).click();
    await expect.poll(aligned).toBe(true);
  }
  await stopSearch.clear();
  await page.setViewportSize({ width: 1100, height: 700 });
  await list.getByRole('button', { name: /^103 / }).click();
  await expect(list.getByRole('heading', { name: 'Stop 103' })).toBeInViewport();
  await page.setViewportSize({ width: 1280, height: 850 });
  await page.setViewportSize({ width: 390, height: 844 });
  const area = (await map.boundingBox())!;
  await page.mouse.move(area.x + 55, area.y + 100);
  await page.mouse.down();
  await page.mouse.move(area.x + 85, area.y + 120, { steps: 3 });
  await map
    .locator('canvas')
    .dispatchEvent('pointercancel', { pointerId: 1, pointerType: 'mouse' });
  await page.mouse.up();
  await map.getByRole('button', { name: 'All drivers' }).click();
  await devonRow.hover();
  await expect(devonPin).toBeInViewport();
  await expect(page.getByRole('searchbox', { name: 'Search drivers' })).toBeVisible();
});

test('a returning map checks the assignment before refreshing its open route once', async ({
  page,
  dispatch,
}) => {
  const alex = driver('Alex Gray', -116.39);
  const replacement = { ...alex, assignmentAt: 2, name: 'Casey Lee' };
  let snapshots = 0;
  const reads: (string | null)[] = [];
  let release!: () => void;
  const wait = new Promise<void>((resolve) => {
    release = resolve;
  });
  await page.route('https://tiles.openfreemap.org/**', (route) => route.abort());
  await page.route('**/api/dsp/live-routes', async (route) => {
    const n = ++snapshots;
    if (n === 2) await wait;
    await route.fulfill({
      json: {
        fixture: false,
        houseNumbersVersion: null,
        cursor: '',
        updatedAt: n === 1 ? 1 : 2,
        drivers: [n < 4 ? alex : replacement],
        timezone: 'America/Denver',
        intervalSeconds: 60,
      } satisfies LiveRoutes,
    });
  });
  await page.route('**/api/dsp/live-routes/*', (route) => {
    reads.push(new URL(route.request().url()).searchParams.get('after'));
    return route.fulfill({
      json: {
        id: alex.id,
        cursor: 'detail-' + reads.length,
        updatedAt: snapshots,
        stops:
          reads.length === 1
            ? []
            : [
                {
                  id: 'step',
                  number: reads.length,
                  position: alex.position,
                  address: '200 Example St',
                  plannedAt: null,
                  expectedAt: null,
                  packages: [],
                },
              ],
      } satisfies LiveRouteDetail,
    });
  });
  await openMap(page, dispatch);
  await page.getByRole('button', { name: /Alex Gray/ }).click();
  await expect(page.getByText('No stops', { exact: true })).toBeVisible();
  await page.evaluate(() => {
    Object.defineProperty(document, 'hidden', { configurable: true, value: true });
    document.dispatchEvent(new Event('visibilitychange'));
    Reflect.deleteProperty(document, 'hidden');
    document.dispatchEvent(new Event('visibilitychange'));
  });
  await expect.poll(() => snapshots).toBe(2);
  expect(reads).toEqual([null]);
  release();
  const list = page.getByRole('region', { name: 'Driver stops' });
  await expect(list.getByRole('button', { name: /^2 / })).toBeVisible();
  expect(reads).toEqual([null, 'detail-1']);
  // A reconnect on the same roster must revalidate too, keeping the patch cursor.
  const reconnect = () => page.evaluate(() => window.dispatchEvent(new Event('online')));
  await reconnect();
  await expect(list.getByRole('button', { name: /^3 / })).toBeVisible();
  expect(reads).toEqual([null, 'detail-1', 'detail-2']);
  await reconnect();
  await expect(page.getByRole('button', { name: /Casey Lee/ })).toBeVisible();
  expect(reads).toEqual([null, 'detail-1', 'detail-2']);
});

// Keep browser timings informational. The invariant is a complete, correctly
// updated fleet after a tab switch with no second full transfer.
for (const size of process.env.DISPATCH_FLEET_BENCH ? [75, 150, 400] : [75]) {
  test(
    'All stops revalidates ' + size + ' routes on return and applies a sparse delivery',
    async ({ page, dispatch }) => {
      await page.emulateMedia({ reducedMotion: 'reduce' });
      const drivers = Array.from({ length: size }, (_, i) => ({
        ...driver('Driver ' + i, -116.5 + i / 1000),
        total: 150,
        completed: 0,
      }));
      const fleet: LiveRoutes = {
        drivers,
        fixture: false,
        houseNumbersVersion: null,
        mapScope: 'simulated',
        cursor: '',
        updatedAt: 1,
        intervalSeconds: 60,
        timezone: 'America/Denver',
      };
      const rows = drivers.map((d, i): LiveMapRoute => ({
        id: d.id,
        assignmentAt: 1,
        stops: Array.from({ length: 150 }, (_, j) => ({
          id: 's' + j,
          number: j + 1,
          state: 'left',
          address: j + 1 + ' Example St',
          reason: null,
          position: { longitude: -116.5 + i / 1000, latitude: 43.62 + j / 5000 },
        })),
      }));
      const total = size * 150;
      const original: LiveOverview = {
        cursor: 'a',
        updatedAt: 1,
        loaded: size,
        left: total,
        completed: 0,
        issues: 0,
        packageIssues: 0,
        refreshing: false,
        routes: rows,
      };
      const changed: LiveOverview = {
        ...original,
        base: 'a',
        cursor: 'b',
        left: total - 1,
        completed: 1,
        routes: [],
        edits: [[drivers[0]!.id, 1, [[0, 's0', 'completed']]]],
      };
      await page.route('https://tiles.openfreemap.org/**', (route) => route.abort());
      await page.route('**/api/dsp/live-routes', (route) => route.fulfill({ json: fleet }));
      const requests: (string | null)[] = [];
      await page.route('**/api/dsp/live-route-stops?*', (route) => {
        const q = new URL(route.request().url()).searchParams;
        if (q.get('view') !== 'all')
          return route.fulfill({ json: { ...original, routes: null } satisfies LiveOverview });
        requests.push(q.get('since'));
        return route.fulfill({ json: requests.length === 1 ? original : changed });
      });
      const map = await openMap(page, dispatch);
      const tabs = map.getByRole('group', { name: 'Map view' });
      const times = [];
      for (const left of [total, total - 1]) {
        const target = map.getByText('Left ' + left, { exact: true });
        const button = tabs.getByRole('button', { name: /All stops/ });
        await button.evaluate((node) =>
          node.addEventListener('click', () => performance.mark('tab-click'), { once: true }),
        );
        await button.click();
        await expect(target).toBeVisible();
        times.push(
          await target.evaluate(() => performance.measure('tab-visible', 'tab-click').duration),
        );
        await tabs.getByRole('button', { name: /Drivers/ }).click();
      }
      expect(requests).toEqual([null, 'points:a']);
      if (process.env.DISPATCH_FLEET_BENCH)
        console.log('All stops', size, 'routes, click to observed count in ms', times);
    },
  );
}
