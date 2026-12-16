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
  await page.getByRole('button', { name: 'Slack DM' }).click();
  const driver = page.getByRole('button', { name: /Jordan Ellis/ });
  await expect(driver).toContainText('Slack');
  await driver.click();
  const sidebar = page.getByRole('complementary').filter({ has: driver });
  await sidebar.getByRole('button', { name: 'Customize' }).click();
  await sidebar.getByRole('button', { name: 'Text (SMS)' }).click();
  await expect(driver).toContainText('SMS');
  await page.getByRole('button', { name: 'Save', exact: true }).click();
  await page.getByRole('button', { name: 'Weekly schedule', exact: true }).click();
  await expect(driver).toContainText('SMS');
  await driver.click();
  await sidebar.getByRole('button', { name: 'Use default' }).click();
  await expect(driver).toContainText('Slack');
});
