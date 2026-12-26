import { test, expect, login, openDsp } from '../../../../core/shell/tests/support/fixtures.js';

test('the fleet map opens a route, keeps stops in place and shows issue packages in the linked list', async ({
  page,
  dispatch,
}) => {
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
  const map = page.getByRole('region', { name: 'Route map' });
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
    .locator('.ol-viewport')
    .dispatchEvent('pointercancel', { pointerId: 1, pointerType: 'mouse' });
  await page.mouse.up();
  await map.getByRole('button', { name: 'All drivers' }).click();
  await expect(driver).toBeInViewport();
  await expect(page.getByRole('searchbox', { name: 'Search drivers' })).toBeVisible();
});
