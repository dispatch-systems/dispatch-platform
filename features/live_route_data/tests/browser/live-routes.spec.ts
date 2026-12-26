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
import type { LiveDriver, LiveRouteDetail, LiveRoutes } from '../../api/index.js';

function tileAt([lon, lat]: [number, number], zoom: number) {
  const n = 2 ** zoom;
  const rad = (lat * Math.PI) / 180;
  const x = Math.floor(((lon + 180) / 360) * n);
  const y = Math.floor(((1 - Math.log(Math.tan(rad) + 1 / Math.cos(rad)) / Math.PI) / 2) * n);
  return `${zoom}/${x}/${y}.pbf`;
}

async function openMap(page: Page, dispatch: Dispatch) {
  const owner = await dispatch.client();
  const north = owner.session.dsps.find((d: { name: string }) => d.name === 'Northline Logistics');
  for (const feature of ['live_route_data', 'live_route_data.map']) {
    const reply = await owner.post('/api/platform/dsps/' + north.id + '/features', {
      feature,
      enabled: true,
    });
    expect(reply.status, reply.body).toBe(200);
  }
  await login(page);
  await openDsp(page, 'Northline Logistics');
  await page.getByRole('link', { name: 'Live Routes', exact: true }).click();
  await atPage(page, 'dsp:live-routes');
  return page.getByRole('region', { name: 'Route map' });
}

test('an empty map fits the first positions and keeps the chosen zoom across an empty poll', async ({
  page,
  dispatch,
}) => {
  await page.emulateMedia({ reducedMotion: 'reduce' });
  const fleet: LiveRoutes = {
    fixture: false,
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
  const driver = (name: string, longitude: number): LiveDriver => ({
    id: name,
    name,
    position: { latitude: 43.62, longitude },
    route: null,
    phone: null,
    van: null,
    pace: null,
    delta: 0,
    completed: 1,
    total: 10,
    packages: 10,
    delivered: 1,
    issues: 0,
    finishAt: null,
  });
  const alex = driver('Alex Gray', -116.39);
  const drivers = [alex, driver('Casey Lee', -116.38)];
  async function refresh(rows: LiveDriver[]) {
    fleet.drivers = rows;
    await page.evaluate(() => document.dispatchEvent(new Event('visibilitychange')));
  }
  const west = map.getByRole('button', { name: /Alex Gray/ });
  const east = map.getByRole('button', { name: /Casey Lee/ });
  const separation = async () => (await east.boundingBox())!.x - (await west.boundingBox())!.x;
  // A route can already have mapped stops before the first driver reports a position.
  await page.route('**/api/dsp/live-routes/*', (route) =>
    route.fulfill({
      json: {
        id: alex.id,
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
                order: null,
                reason: null,
                startAt: null,
                endAt: null,
                executedAt: null,
                task: 'Delivery',
              },
            ],
          },
        ],
      } satisfies LiveRouteDetail,
    }),
  );
  await refresh([{ ...alex, position: null }]);
  const openAlex = page
    .getByRole('region', { name: 'Drivers' })
    .getByRole('button', { name: /Alex Gray/ });
  await openAlex.click();
  const stop = map.getByRole('button', { name: /^Stop 2 ·/ });
  const back = map.getByRole('button', { name: 'All drivers' });
  await expect(stop).toBeInViewport();
  await back.click();
  await expect(stop).toHaveCount(0);
  // Freeze the first animated fit, then interrupt it by opening the driver.
  // Returning should restore the destination, not the frame we interrupted.
  await page.clock.setFixedTime(new Date());
  await page.emulateMedia({ reducedMotion: 'no-preference' });
  await refresh(drivers);
  await expect(west).toBeAttached();
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await openAlex.click();
  await expect(stop).toBeInViewport();
  await back.click();
  await expect(west).toBeInViewport();
  await expect(east).toBeInViewport();
  await expect.poll(separation).toBeGreaterThan((await map.boundingBox())!.width / 2);
  const fitted = await separation();
  await map.getByRole('button', { name: 'Zoom out' }).click();
  await expect.poll(separation).toBeLessThan(fitted * 0.75);
  const zoomed = await west.boundingBox();
  await refresh([]);
  await expect(empty).toBeVisible();
  await expect(west).toHaveCount(0);
  await expect(map).toBeVisible();
  await refresh(drivers);
  await expect.poll(() => west.boundingBox()).toEqual(zoomed);
});

test('the fleet map opens a route, keeps stops in place and shows issue packages in the linked list', async ({
  page,
  dispatch,
}) => {
  const map = await openMap(page, dispatch);
  const driver = map.getByRole('button', { name: /Devon Whitaker/ });
  await expect(driver).toBeVisible();
  await expect(driver).toHaveCSS('width', '30px');
  await page.getByRole('button', { name: 'Full screen', exact: true }).click();
  await expect(page.getByRole('button', { name: 'Exit full screen' })).toBeVisible();
  await driver.click();
  const list = page.getByRole('region', { name: 'Driver stops' });
  const issue = map.getByRole('button', { name: /^Stop 40 ·/ });
  const done = map.getByRole('button', { name: /^Stop 41 ·/ });
  await expect(done.getByText('41', { exact: true })).toBeVisible();
  // Both deliveries go to the same building. A pan, zoom or resize must never fan them out.
  const aligned = async () => {
    const [a, b] = await Promise.all([issue.boundingBox(), done.boundingBox()]);
    return (
      a &&
      b &&
      Math.abs(a.x + a.width / 2 - b.x - b.width / 2) < 0.1 &&
      Math.abs(a.y + a.height / 2 - b.y - b.height / 2) < 0.1
    );
  };
  await expect.poll(aligned).toBe(true);
  await list.getByRole('button', { name: /^103 / }).click();
  await expect(map.getByRole('button', { name: /^Stop 103 ·/ })).toHaveAttribute(
    'aria-pressed',
    'true',
  );
  await list.getByRole('button', { name: 'Next stop' }).click();
  await expect(map.getByRole('button', { name: /^Stop 104 ·/ })).toHaveAttribute(
    'aria-pressed',
    'true',
  );
  await map.getByRole('button', { name: 'Fit map' }).click();
  await expect(issue).toBeInViewport();
  await issue.click();
  await expect(list.getByRole('button', { name: /Issues/ })).toHaveAttribute(
    'aria-pressed',
    'true',
  );
  await list.getByRole('button', { name: /TBA.*Issue/ }).click();
  await expect(
    list.getByRole('definition').filter({ hasText: 'Customer unavailable' }),
  ).toBeVisible();
  await expect(list.getByRole('button', { name: /TBA.*Delivered/ })).toBeVisible();
  await page.getByRole('button', { name: 'Exit full screen' }).click();
  await expect(page.getByRole('button', { name: 'Full screen', exact: true })).toBeVisible();
  await page.emulateMedia({ reducedMotion: 'reduce' });
  let seed = 6721;
  for (let i = 0; i < 5; i++) {
    seed = (seed * 16807) % 2147483647;
    await page.setViewportSize({ width: 360 + (seed % 1120), height: 760 + (seed % 225) });
    await map.getByRole('button', { name: i % 2 ? 'Zoom out' : 'Zoom in' }).click();
    await expect.poll(aligned).toBe(true);
  }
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
  await expect(driver).toBeInViewport();
  await expect(page.getByRole('searchbox', { name: 'Search drivers' })).toBeVisible();
});
