import { collectNow } from '../../../../core/collection/tests/support/collect.js';
import { collectRoster } from '../../../driver_profiles/tests/support/roster.js';
import { connect } from '../../../slack/tests/support/slack.js';
import { test, expect, login, openDsp } from '../../../../core/shell/tests/support/fixtures.js';

// The seeded DSP has every feature switched on, its owner holds every permission, and it starts
// with a Shift reminder, off.

test('an automation is made from a template, and the list shows it switched on', async ({
  page,
}) => {
  await login(page);
  await openDsp(page, 'Northline Logistics');
  await page.getByRole('link', { name: 'Automations', exact: true }).click();
  await expect(page.getByRole('heading', { name: 'Automations', level: 1 })).toBeVisible();
  const switches = page.getByRole('switch', { name: 'Shift reminder on' });
  await expect(switches).toHaveCount(1);
  await expect(switches).not.toBeChecked();

  await page.getByRole('button', { name: 'New automation' }).first().click();
  await expect(page.getByRole('heading', { name: 'New automation', level: 1 })).toBeVisible();
  await page
    .getByRole('article')
    .filter({ hasText: 'Shift reminder' })
    .getByRole('button', { name: 'Use' })
    .click();
  await expect(page.getByRole('heading', { name: 'Shift reminder', level: 1 })).toBeVisible();
  // With nobody scheduled tomorrow, the message reads as one example text.
  await expect(
    page.getByText("Hi Aisha, you're scheduled tomorrow, Thursday. Your shift starts at 10:20 AM."),
  ).toBeVisible();
  await page.getByRole('combobox', { name: 'To' }).selectOption('backups');
  // Its time is picked from a menu of quarter hours.
  await page.getByRole('combobox', { name: 'Time' }).selectOption({ label: '7:15 PM' });
  await page.getByRole('button', { name: 'Save' }).click();

  await expect(page.getByRole('heading', { name: 'Automations', level: 1 })).toBeVisible();
  await expect(switches).toHaveCount(2);
  await expect(page.getByText('Everyone scheduled tomorrow and backups')).toBeVisible();
  await expect(page.getByText('Every day at 7:15 PM')).toBeVisible();
  await expect(switches.last()).toBeChecked();

  // A switch on its card turns it off at once, and it stays off.
  await switches.last().click();
  await expect(switches.last()).not.toBeChecked();
  await page.reload();
  await expect(switches).toHaveCount(2);
  await expect(page.getByRole('switch', { checked: true })).toHaveCount(0);
});

test('an editor with changes asks before it is left, by its own Back or the browser’s', async ({
  page,
}) => {
  await login(page);
  await openDsp(page, 'Northline Logistics');
  await page.getByRole('link', { name: 'Automations', exact: true }).click();
  await page.getByRole('button', { name: 'New automation' }).first().click();
  await page
    .getByRole('article')
    .filter({ hasText: 'Shift reminder' })
    .getByRole('button', { name: 'Use' })
    .click();
  const editor = page.getByRole('heading', { name: 'Shift reminder', level: 1 });
  await expect(editor).toBeVisible();
  const asks = page.getByRole('dialog', { name: 'Save changes?' });

  // Unchanged, Back just goes; changed, it asks, and Discard goes on.
  await page.getByRole('button', { name: 'Back' }).click();
  await expect(page.getByRole('heading', { name: 'New automation', level: 1 })).toBeVisible();
  await page
    .getByRole('article')
    .filter({ hasText: 'Shift reminder' })
    .getByRole('button', { name: 'Use' })
    .click();
  await page.getByRole('combobox', { name: 'To' }).selectOption('backups');
  await page.getByRole('button', { name: 'Back' }).click();
  await expect(asks).toBeVisible();
  await asks.getByRole('button', { name: 'Discard changes' }).click();
  await expect(page.getByRole('heading', { name: 'New automation', level: 1 })).toBeVisible();

  // The browser's Back asks too, and Save keeps what was written.
  await page
    .getByRole('article')
    .filter({ hasText: 'Shift reminder' })
    .getByRole('button', { name: 'Use' })
    .click();
  await page.getByRole('combobox', { name: 'To' }).selectOption('backups');
  await page.goBack();
  await expect(asks).toBeVisible();
  await expect(editor).toBeVisible();
  await asks.getByRole('button', { name: 'Save' }).click();
  await expect(asks).toBeHidden();
  await page.getByRole('link', { name: 'Automations', exact: true }).click();
  await expect(page.getByText('Everyone scheduled tomorrow and backups')).toBeVisible();
});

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
