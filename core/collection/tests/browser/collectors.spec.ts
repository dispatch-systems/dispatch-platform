import { test, expect, login, openDsp } from '../../../shell/tests/support/fixtures.js';
import type { Job } from '../../api/index.js';

test('a Collect now answered after its schedule was saved leaves the schedule as saved', async ({
  page,
}) => {
  await login(page);
  await openDsp(page, 'Northline Logistics');
  await page
    .getByRole('navigation', { name: 'Primary navigation' })
    .getByRole('button', { name: 'Settings', exact: true })
    .click();
  await page
    .getByRole('navigation', { name: 'Settings', exact: true })
    .getByRole('link', { name: 'Collectors', exact: true })
    .click();
  const collections = page.getByRole('navigation', { name: 'Collections', exact: true });
  const listed = collections.getByRole('button', { name: /^Vans/ });
  await listed.click();
  const vans = page.getByRole('region', { name: 'Vans', exact: true });
  let answer = () => {};
  const held = new Promise<void>((resolve) => (answer = resolve));
  await page.route('**/api/dsp/collectors/*/collect', async (route) => {
    await held;
    await route.fulfill({ json: [] satisfies Job[] });
  });
  await vans.getByRole('button', { name: 'Collect now', exact: true }).click();
  // Another collection opened and left again meanwhile, too.
  await collections.getByRole('button', { name: /^Timecards/ }).click();
  await listed.click();
  await vans.getByRole('button', { name: 'Add rule' }).click();
  await vans.getByLabel('Time 1').fill('16:00');
  const reread = page.waitForResponse((response) => response.url().endsWith('/api/dsp/collectors'));
  await vans.getByRole('button', { name: 'Save', exact: true }).click();
  await expect(listed).toContainText('Every day at 4:00 PM');
  await reread;
  // Nothing is read again from here on, so what the answer itself puts up stays there.
  await page.route('**/api/dsp/collectors', () => undefined);
  answer();
  await expect(vans.getByRole('definition').first()).toHaveText('Collecting');
  await expect(listed).toContainText('Every day at 4:00 PM');
});
