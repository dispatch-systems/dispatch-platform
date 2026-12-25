import { test, expect, atPage, demo, login } from '../../../shell/tests/support/fixtures.js';
import {
  clockVisible,
  countUpdateChecks,
  loginWithClock,
  runAnswered,
  type BrowserUpdate,
} from '../support/update.js';

// Keep the loaded HTML deliberately old after refresh to exercise the loop guard too.
test('completed update waits for two idle seconds, restores filters, and reloads once', async ({
  page,
}) => {
  const errors: string[] = [];
  page.on('pageerror', (error) => errors.push(error.message));
  let ready = false;
  let checks = 0;
  let loads = 0;
  page.on('load', () => loads++);
  await page.route('**/api/browser-update', (route) => {
    checks++;
    return route.fulfill({ json: { build: 'a'.repeat(64), ready } satisfies BrowserUpdate });
  });
  await loginWithClock(page);
  await page.clock.pauseAt(new Date(Date.now() + 1000));
  await page.getByLabel('Search DSPs').fill('Summit');
  const initialLoads = loads;
  await runAnswered(page, 35000);
  expect(loads).toBe(initialLoads);
  ready = true;
  const before = checks;
  for (let i = 0; i < 34; i++) {
    await page.mouse.move(50 + i, 50);
    await page.clock.runFor(1000);
  }
  await expect.poll(() => checks).toBeGreaterThan(before);
  await page.mouse.move(30, 30);
  await page.clock.runFor(1900);
  expect(loads).toBe(initialLoads);
  await page.mouse.move(40, 40);
  await page.clock.runFor(1900);
  expect(loads).toBe(initialLoads);
  // The final health confirmation may need a network round trip.
  await page.clock.runFor(300);
  await page.clock.runFor(300);
  await expect
    .poll(async () => {
      await page.clock.runFor(250);
      return loads;
    })
    .toBe(initialLoads + 1);
  await clockVisible(page, page.getByLabel('Search DSPs'));
  await expect(page.getByLabel('Search DSPs')).toHaveValue('Summit');
  const dsps = page.getByRole('region', { name: 'DSPs', exact: true });
  await expect(dsps.getByRole('button', { name: /Summit Delivery/ })).toBeVisible();
  await expect(dsps.getByRole('button', { name: /Northline Logistics/ })).toHaveCount(0);
  await runAnswered(page, 12000);
  expect(loads).toBe(initialLoads + 1);
  expect(errors).toEqual([]);
});

test('the audit log keeps its filters through an automatic update', async ({ page }) => {
  let ready = false;
  let loads = 0;
  page.on('load', () => loads++);
  await page.route('**/api/browser-update', (route) =>
    route.fulfill({ json: { build: 'c'.repeat(64), ready } satisfies BrowserUpdate }),
  );
  await loginWithClock(page);
  await page.getByRole('link', { name: 'Audit log', exact: true }).click();
  await page.getByRole('button', { name: /^DSPs/ }).click();
  await page.getByLabel('Search activity').fill('Northline');
  await page.getByLabel('Date range').selectOption({ label: 'Last 7 days' });
  await page.getByLabel('DSP', { exact: true }).selectOption({ label: 'Northline Logistics' });
  await page.clock.runFor(500);
  await expect(page.getByRole('listitem').filter({ hasText: 'created Northline' })).toBeVisible();
  const initialLoads = loads;
  ready = true;
  await runAnswered(page, 30000);
  await expect
    .poll(async () => {
      await page.clock.runFor(1000);
      return loads;
    })
    .toBe(initialLoads + 1);
  await expect(page.getByLabel('Search activity')).toHaveValue('Northline');
  await expect(page.getByLabel('Date range')).toHaveValue('7');
  await expect(page.getByLabel('DSP', { exact: true })).toHaveValue(/.+/);
  await expect(page.getByRole('button', { name: /^DSPs/ })).toHaveAttribute('aria-pressed', 'true');
  await expect(page.getByRole('listitem').filter({ hasText: 'created Northline' })).toBeVisible();
});

test('open editing dialog protects input until it closes', async ({ page }) => {
  let ready = false;
  let loads = 0;
  page.on('load', () => loads++);
  await page.route('**/api/browser-update', (route) =>
    route.fulfill({ json: { build: 'b'.repeat(64), ready } satisfies BrowserUpdate }),
  );
  await loginWithClock(page);
  await page.getByRole('button', { name: 'Create new DSP' }).click();
  const dialog = page.getByRole('dialog');
  await expect(dialog).toBeVisible();
  await dialog.locator('input[type="email"]').fill('unsaved@example.test');
  await page.clock.pauseAt(new Date(Date.now() + 1000));
  const before = loads;
  ready = true;
  await runAnswered(page, 35000);
  expect(loads).toBe(before);
  await expect(dialog.locator('input[type="email"]')).toHaveValue('unsaved@example.test');
  await dialog.getByRole('button', { name: 'Cancel', exact: true }).click();
  await page.clock.runFor(1900);
  expect(loads).toBe(before);
  await page.clock.runFor(500);
  await page.clock.runFor(500);
  await expect
    .poll(async () => {
      await page.clock.runFor(250);
      return loads;
    })
    .toBe(before + 1);
});

test('unavailable update check does not refresh or interrupt sign in', async ({ page }) => {
  let loads = 0;
  page.on('load', () => loads++);
  await page.route('**/api/browser-update', (route) =>
    route.fulfill({ status: 503, body: 'Restarting' }),
  );
  // Freeze before navigation so animation frames cannot advance past a wall-clock target.
  await page.clock.install({ time: new Date('2026-09-20T12:00:00Z') });
  await page.clock.pauseAt(new Date('2026-09-20T12:01:00Z'));
  await countUpdateChecks(page);
  await page.goto('/');
  await clockVisible(page, page.getByLabel('Email address'));
  await page.getByLabel('Email address').fill(demo.email);
  await runAnswered(page, 35000);
  expect(loads).toBe(1);
  await expect(page.getByLabel('Email address')).toHaveValue(demo.email);
  await page.getByLabel('Password', { exact: true }).fill(demo.password);
  await page.getByRole('button', { name: 'Sign in', exact: true }).click();
  await clockVisible(page, page.getByRole('heading', { name: 'DSPs', exact: true }));
  await expect(page.getByRole('heading', { name: 'DSPs', exact: true })).toBeVisible();
  await runAnswered(page, 35000);
  expect(loads).toBe(1);
});

test('a page whose script is gone reloads itself into a newer build, and says it could not load without one', async ({
  page,
}) => {
  let released = false;
  let gone = false;
  let loads = 0;
  let errors = 0;
  page.on('request', (request) => {
    if (!request.isNavigationRequest()) return;
    // A page loaded afresh asks for the scripts the server has.
    loads++;
    gone = false;
  });
  page.on('console', (message) => {
    if (message.text() === 'load error shown') errors++;
  });
  await page.addInitScript(() => {
    let shown = false;
    new MutationObserver(() => {
      const before = shown;
      shown = Boolean(document.querySelector('[role="alert"]'));
      if (shown && !before) console.log('load error shown');
    }).observe(document, { childList: true, subtree: true });
  });
  await page.route('**/assets/*.js', (route) =>
    gone ? route.fulfill({ status: 404 }) : route.fallback(),
  );
  await page.route('**/api/browser-update', (route) =>
    released
      ? route.fulfill({ json: { build: 'd'.repeat(64), ready: true } satisfies BrowserUpdate })
      : route.continue(),
  );
  await login(page);
  await atPage(page, 'platform:dsps');

  gone = true;
  await page.getByRole('link', { name: 'Audit log', exact: true }).click();
  await expect(page.getByRole('button', { name: 'Reload page', exact: true })).toBeVisible();
  expect({ loads, errors }).toEqual({ loads: 1, errors: 1 });

  released = true;
  await page.getByRole('link', { name: 'New Clients', exact: true }).click();
  await atPage(page, 'platform:new-clients');
  expect({ loads, errors }).toEqual({ loads: 2, errors: 1 });
});
