import {
  test,
  expect,
  login,
  demo,
  atHome,
  atPage,
} from '../../../../core/shell/tests/support/fixtures.js';
import type { DailyTimecardPage } from '../../api/index.js';

test('timecards load and recover from a real disconnect while the browser keeps reporting offline', async ({
  page,
  context,
}) => {
  let name = 'First Driver';
  await page.route('**/api/dsp/timecards/page?*', (route) => {
    const date = new URL(route.request().url()).searchParams.get('date')!;
    return route.fulfill({
      json: {
        rows: [{ name, date, employeeCode: 'E001', status: 'Complete', hours: 8, punches: [] }],
        total: 1,
        available: true,
        collectedAt: null,
      } satisfies DailyTimecardPage,
    });
  });
  await login(page, demo.member);
  await atHome(page);
  await page.getByRole('link', { name: 'Timecard', exact: true }).click();
  await atPage(page, 'dsp:paycom');
  const driver = (who: string) => page.getByRole('button', { name: 'View punches for ' + who });
  await expect(driver(name)).toBeVisible();

  // Same server and session, but the browser now always reports offline, even on reload.
  await page.addInitScript(() => {
    Object.defineProperty(navigator, 'onLine', { value: false });
    window.addEventListener('online', (event) => event.stopImmediatePropagation(), true);
  });
  // A real sign-in session can prove connectivity even when a network blocks the health check.
  await page.route('**/api/health', (route) => route.abort());
  name = 'Second Driver';
  await page.reload();
  await atPage(page, 'dsp:paycom');
  await expect(driver(name)).toBeVisible();
  const offline = page.getByText(/You’re offline/);
  await expect(offline).toHaveCount(0);

  // A real outage keeps the rows. Restoring the network alone must refresh them.
  await page.unroute('**/api/health');
  await context.setOffline(true);
  await expect(offline).toBeVisible();
  await expect(driver(name)).toBeVisible();
  name = 'Third Driver';
  await context.setOffline(false);
  await expect(driver(name)).toBeVisible();
  await expect(offline).toHaveCount(0);
});
