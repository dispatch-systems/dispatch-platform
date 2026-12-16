import { collectNow } from '../../../core/collection/tests/support/collect.js';
import { collectRoster } from '../../../features/driver_profiles/tests/support/roster.js';
import { connect } from '../../../features/slack/tests/support/slack.js';
import { test, expect, login, openDsp } from '../../../core/shell/tests/support/fixtures.js';

test('a weekly schedule routes one driver by SMS without changing the Slack default', async ({
  page,
  dispatch,
}) => {
  const owner = await dispatch.client();
  await collectRoster(owner);
  await collectNow(owner, 'shifts', 'week');
  await connect(owner);
  await login(page);
  await openDsp(page, 'Northline Logistics');
  await page.getByRole('link', { name: 'Automations', exact: true }).click();
  await page.getByRole('button', { name: 'New automation' }).first().click();
  await page
    .getByRole('article')
    .filter({ hasText: 'Weekly schedule' })
    .getByRole('button', { name: 'Use' })
    .click();
  const click = (name: string) => page.getByRole('button', { name, exact: true }).click();
  await click('Continue to delivery');
  await click('Slack DM');
  await click('Continue to message');
  await page.getByRole('checkbox', { name: 'Days off' }).check();
  await click('Continue to review');
  await click('Review drivers');
  const driver = page.getByRole('button', { name: /Jordan Ellis/ });
  await expect(driver).toContainText('Slack');
  await driver.click();
  await click('Text (SMS)');
  await click('Apply');
  await expect(driver).toContainText('SMS');
  await click('Done');
  await click('Save automation');
  await click('Weekly schedule');
  await expect(page.getByRole('button', { name: /^Delivery/ })).toContainText('Slack DM');
  await expect(driver).toHaveCount(0);
  await page.getByRole('button', { name: /^Message/ }).click();
  await expect(page.getByRole('checkbox', { name: 'Days off' })).toBeChecked();
  await click('Done');
  await page.getByRole('button', { name: /^Drivers/ }).click();
  await expect(driver).toContainText('SMS');
  await driver.click();
  await click('Use default');
  await expect(driver).toContainText('Slack');
  await click('Done');
  await click('Review');
  await click('Save changes');
  await click('Weekly schedule');
  await page.getByRole('button', { name: /^Drivers/ }).click();
  await expect(driver).toContainText('Slack');
});

test('manual schedules let a manager review employees and send only to those checked', async ({
  page,
  dispatch,
}) => {
  const owner = await dispatch.client();
  await collectRoster(owner);
  await collectNow(owner, 'shifts', 'manual');
  await login(page);
  await openDsp(page, 'Northline Logistics');
  await page.getByRole('link', { name: 'Automations', exact: true }).click();
  const click = (name: string) => page.getByRole('button', { name, exact: true }).click();
  await page.getByRole('button', { name: 'New automation' }).first().click();
  await page
    .getByRole('article')
    .filter({ hasText: 'Weekly schedule' })
    .getByRole('button', { name: 'Use' })
    .click();
  await click('Manual only');
  await expect(page.getByRole('combobox', { name: 'Time' })).toHaveCount(0);
  await page.getByRole('checkbox', { name: 'Include backups' }).check();
  await click('Continue to delivery');
  await click('Continue to message');
  await click('Continue to review');
  await expect(page.getByRole('switch')).toHaveCount(0);
  await click('Save automation');
  const card = page.getByRole('article').filter({ hasText: 'Weekly schedule' });
  await expect(card).toContainText('Manual only');
  await card.getByRole('button', { name: 'Run now' }).click();
  const dialog = page.getByRole('dialog');
  await expect(dialog.getByRole('checkbox', { name: 'Jordan Ellis' })).toBeChecked();
  await click('Clear all');
  await expect(dialog.getByRole('button', { name: 'Send to 0 employees' })).toBeDisabled();
  const search = dialog.getByRole('searchbox');
  await search.fill('Jordan');
  await dialog.getByRole('checkbox', { name: 'Jordan Ellis' }).check();
  await search.clear();
  await expect(dialog.getByRole('checkbox', { checked: true })).toHaveCount(1);
  await click('Send to 1 employee');
  await expect(page.getByText(/^Run by /)).toBeVisible();
  await expect(page.getByRole('table')).toContainText('Jordan Ellis');
  await expect(page.getByRole('table')).not.toContainText('Cam Hayes');
});
