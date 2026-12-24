import type { Page } from '@playwright/test';
import {
  test,
  expect,
  login,
  signIn,
  demo,
  type Dispatch,
} from '../../../shell/tests/support/fixtures.js';

/** Has the owner disable Summit Delivery long after signing in, which asks them to confirm it's them. */
async function disableLongAfterSigningIn(page: Page, dispatch: Dispatch) {
  await login(page);
  await page
    .getByRole('region', { name: 'DSPs', exact: true })
    .getByRole('button', { name: /Summit Delivery/ })
    .click();
  // Signed in by now: the list shows only to a session.
  dispatch.database('data/platform/accounts.sqlite', (db) => {
    db.prepare('UPDATE sessions SET created_at=0').run();
    db.prepare('UPDATE session_security SET verified_at=0, password_verified_at=0').run();
  });
  const detail = page.getByRole('region', { name: 'Summit Delivery' });
  await detail.getByLabel('Actions for Summit Delivery').click();
  await page.getByRole('button', { name: 'Disable DSP', exact: true }).click();
  const disable = page.getByRole('dialog', { name: 'Disable Summit Delivery?' });
  await disable.getByRole('button', { name: 'Disable DSP', exact: true }).click();
  return { detail, disable, confirm: page.getByRole('dialog', { name: 'Confirm it’s you' }) };
}

test('long after signing in, disabling a DSP asks the owner to confirm it’s them, then goes through', async ({
  page,
  dispatch,
}) => {
  const { detail, disable, confirm } = await disableLongAfterSigningIn(page, dispatch);
  await confirm.getByLabel('Password', { exact: true }).fill(demo.password);
  await confirm.getByRole('button', { name: 'Verify password', exact: true }).click();
  // Verified, the DSP is disabled without asking again.
  await expect(page.getByText('DSP disabled', { exact: true })).toBeVisible();
  await expect(confirm).toHaveCount(0);
  await expect(disable).toHaveCount(0);
  await expect(detail.getByRole('heading', { name: /Disabled/ })).toBeVisible();
});

test('signing out from the prompt to confirm it’s you closes it for whoever signs in next', async ({
  page,
  dispatch,
}) => {
  const { confirm } = await disableLongAfterSigningIn(page, dispatch);
  await confirm.getByRole('button', { name: 'Sign out', exact: true }).click();
  await signIn(page);
  await expect(page.getByRole('region', { name: 'DSPs', exact: true })).toBeVisible();
  await expect(confirm).toHaveCount(0);
});

test('the table shows a count’s DSPs, opens one across the page, another from beside its name, and Back returns to them all', async ({
  page,
}) => {
  await login(page);
  const table = page.getByRole('region', { name: 'DSPs', exact: true });
  // A count shows only its DSPs.
  const counts = page.getByRole('group', { name: 'DSP summary' });
  await counts.getByRole('button', { name: /Online/ }).click();
  await expect(table.getByRole('button', { name: /Dev DSP/ })).toBeVisible();
  await expect(table.getByRole('button', { name: /Northline Logistics/ })).toHaveCount(0);
  await counts.getByRole('button', { name: /DSPs/ }).click();
  await table.getByRole('button', { name: /Northline Logistics/ }).click();
  const northline = page.getByRole('region', { name: 'Northline Logistics', exact: true });
  // A DSP opens on its features.
  await expect(northline.getByRole('tab', { name: 'Features', exact: true })).toHaveAttribute(
    'aria-selected',
    'true',
  );
  await expect(table).toHaveCount(0);

  await northline.getByRole('button', { name: 'Switch DSP', exact: true }).click();
  const switcher = page.getByRole('dialog', { name: 'Switch DSP' });
  await switcher.getByLabel('Search DSPs').fill('Summit');
  await switcher.getByRole('button', { name: /Summit Delivery/ }).click();
  await expect(page.getByRole('region', { name: 'Summit Delivery', exact: true })).toBeVisible();
  await expect(switcher).toHaveCount(0);

  await page.goBack();
  await expect(northline).toBeVisible();
  await page.goBack();
  await expect(table.getByRole('button', { name: /Summit Delivery/ })).toBeVisible();
  await expect(northline).toHaveCount(0);
});

test('a backup schedule switch turns at once and leaves the tab as it was while it saves', async ({
  page,
}) => {
  await login(page);
  await page
    .getByRole('region', { name: 'DSPs', exact: true })
    .getByRole('button', { name: /Northline Logistics/ })
    .click();
  const pane = page.getByRole('region', { name: 'Northline Logistics', exact: true });
  const tab = pane.getByRole('tab', { name: 'Backups', exact: true });
  await tab.click();
  const backups = pane.getByRole('region', { name: 'Backups', exact: true });
  const on = backups.getByRole('switch', { name: 'On schedule' });
  const was = await on.isChecked();
  const turning = '**/backups/switch';
  let release = () => {};
  const held = new Promise<void>((resolve) => (release = resolve));
  await page.route(turning, async (route) => {
    await held;
    await route.continue();
  });
  await on.click();
  await expect(on).toBeChecked({ checked: !was });
  await expect(on).toBeEnabled();
  await expect(backups.getByRole('button', { name: 'Add rule' })).toBeEnabled();
  const answered = page.waitForResponse((response) => response.url().endsWith('/backups/switch'));
  release();
  await answered;
  await page.unroute(turning);
  await expect(on).toBeChecked({ checked: !was });
  await page.reload();
  await tab.click();
  await expect(on).toBeChecked({ checked: !was });
});
