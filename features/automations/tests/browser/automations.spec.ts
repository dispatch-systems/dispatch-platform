import { test, expect, login, openDsp } from '../../../../core/shell/tests/support/fixtures.js';

// The seeded DSP has every feature switched on, and its owner holds every permission.

test('Automations opens from the sidebar of a DSP that has it', async ({ page }) => {
  await login(page);
  await openDsp(page, 'Northline Logistics');
  await page.getByRole('link', { name: 'Automations', exact: true }).click();
  await expect(page.getByRole('heading', { name: 'Automations', level: 1 })).toBeVisible();
});
