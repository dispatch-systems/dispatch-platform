import type { Page } from '@playwright/test';
import {
  test,
  expect,
  login,
  signIn,
  atPage,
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
  await atPage(page, 'platform:dsps');
  await expect(confirm).toHaveCount(0);
});

test('a DSP’s row says what’s broken there, on a phone too, and the page when that can’t be read', async ({
  page,
  dispatch,
}) => {
  dispatch.database('data/platform/accounts.sqlite', (db) =>
    db.exec(`
      INSERT INTO troubles(id,dsp_id,words,began_at)
        SELECT id||':'||words,id,words,0 FROM dsps
        JOIN (SELECT 'Paycom needs verification' words UNION SELECT 'DVIC failed')
        WHERE name='Northline Logistics';
    `),
  );
  await login(page);
  const table = page.getByRole('region', { name: 'DSPs', exact: true });
  const row = (name: string) =>
    table.getByRole('row', { name }).or(table.getByRole('listitem').filter({ hasText: name }));
  for (const [width, height] of [
    [1920, 1080],
    [390, 844],
  ] as const) {
    await page.setViewportSize({ width, height });
    const northline = row('Northline Logistics');
    await expect(northline.getByText('Paycom needs verification', { exact: true })).toBeVisible();
    await expect(northline.getByText('DVIC failed', { exact: true })).toBeVisible();
    await expect(row('Summit Delivery').getByText('DVIC failed')).toHaveCount(0);
  }
  await page.route('**/api/platform/troubles', (route) =>
    route.fulfill({ status: 503, json: { error: 'unavailable', message: 'Busy' } }),
  );
  await table.getByRole('button', { name: 'Refresh DSPs' }).click();
  await expect(page.getByText('Busy')).toBeVisible();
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

test('unsaved edits of a DSP’s backup schedule are asked about, however its tab is left, and a refused save’s error goes with them', async ({
  page,
  dispatch,
}) => {
  await login(page);
  const table = page.getByRole('region', { name: 'DSPs', exact: true });
  await table.getByRole('button', { name: /Northline Logistics/ }).click();
  const northline = page.getByRole('region', { name: 'Northline Logistics', exact: true });
  const summit = page.getByRole('region', { name: 'Summit Delivery', exact: true });
  await northline.getByRole('tab', { name: 'Backups', exact: true }).click();
  const at = page.url();
  const ask = page.getByRole('dialog', { name: 'Save changes?' });
  const discard = ask.getByRole('button', { name: 'Discard changes' });
  const edit = (pane = northline) => pane.getByRole('button', { name: 'Add rule' }).click();
  const deletes = northline.getByRole('button', { name: 'Delete rule' });

  // Another tab: the edits stay while it asks, and Escape doesn't get past the question.
  await expect(deletes).toHaveCount(1);
  await edit();
  await northline.getByRole('tab', { name: 'Features', exact: true }).click();
  await expect(ask).toContainText('Northline Logistics’s schedule has unsaved changes.');
  await page.keyboard.press('Escape');
  await expect(ask).toBeVisible();
  await expect(deletes).toHaveCount(2);
  await discard.click();
  await expect(northline.getByRole('tab', { name: 'Features', exact: true })).toHaveAttribute(
    'aria-selected',
    'true',
  );
  await northline.getByRole('tab', { name: 'Backups', exact: true }).click();
  await expect(deletes).toHaveCount(1);

  // Another DSP, the address staying put meanwhile; then the browser's Back from it.
  await edit();
  await northline.getByRole('button', { name: 'Switch DSP', exact: true }).click();
  await page
    .getByRole('dialog', { name: 'Switch DSP' })
    .getByRole('button', { name: /Summit Delivery/ })
    .click();
  await expect(ask).toBeVisible();
  await expect(page).toHaveURL(at);
  await discard.click();
  await expect(summit).toBeVisible();
  await edit(summit);
  await page.goBack();
  await expect(ask).toBeVisible();
  await discard.click();
  await expect(northline).toBeVisible();

  // All DSPs, once its edits are saved.
  await edit();
  await northline.getByLabel('Time 1').fill('06:00');
  await northline.getByRole('button', { name: 'All DSPs', exact: true }).click();
  await expect(ask).toBeVisible();
  await expect(page).toHaveURL(at);
  await ask.getByRole('button', { name: 'Save changes' }).click();
  await expect(table).toBeVisible();
  await expect(ask).toHaveCount(0);
  await table.getByRole('button', { name: /Northline Logistics/ }).click();
  await expect(deletes).toHaveCount(2);

  // While a save is on its way the page stays, with nothing asked: its edits can't be discarded.
  await edit();
  let land = () => {};
  const landing = new Promise<void>((resolve) => (land = resolve));
  await page.route('**/backups/schedule', async (route) => {
    await landing;
    await route.continue();
  });
  await northline.getByLabel('Time 1').fill('06:30');
  await northline.getByRole('button', { name: 'Save', exact: true }).click();
  await northline.getByRole('tab', { name: 'Features', exact: true }).click();
  await expect(northline.getByRole('button', { name: 'Saving…' })).toBeVisible();
  await expect(ask).toHaveCount(0);
  land();
  await expect(northline.getByRole('button', { name: 'Saving…' })).toHaveCount(0);
  await expect(deletes).toHaveCount(3);
  await page.unroute('**/backups/schedule');

  // A save another session passed is refused, which keeps the page, and its error goes as the
  // edits are discarded, or the schedule is read again.
  const owner = await dispatch.client();
  const dsps: { id: string; name: string }[] = await owner.read('/api/platform/dsps');
  const { id } = dsps.find(({ name }) => name === 'Northline Logistics')!;
  const schedule = `/api/platform/dsps/${id}/backups`;
  const refused = northline.getByRole('alert');
  for (const way of ['Cancel', 'Reload schedule']) {
    await edit();
    await northline.getByLabel('Time 1').fill('07:00');
    const { rules, revision } = await owner.read(schedule);
    const [, ...kept] = rules.map(({ nextRun: _, ...rule }: { nextRun: unknown }) => rule);
    const passed = await owner.post(`${schedule}/schedule`, { rules: kept, revision });
    expect(passed.status, passed.body).toBe(200);
    await northline.getByRole('button', { name: 'All DSPs', exact: true }).click();
    await ask.getByRole('button', { name: 'Save changes' }).click();
    await expect(refused).toHaveText(
      'This schedule changed in another session. Reload it before saving.',
    );
    await expect(ask).toHaveCount(0);
    await northline.getByRole('button', { name: way, exact: true }).click();
    await expect(refused).toHaveCount(0);
    await expect(deletes).toHaveCount(kept.length);
  }
});

test('a DSP’s backup schedule stays as it was saved until it is read again', async ({ page }) => {
  await login(page);
  await page
    .getByRole('region', { name: 'DSPs', exact: true })
    .getByRole('button', { name: /Summit Delivery/ })
    .click();
  const summit = page.getByRole('region', { name: 'Summit Delivery', exact: true });
  await summit.getByRole('tab', { name: 'Backups', exact: true }).click();
  await summit.getByRole('button', { name: 'Add rule' }).click();
  await summit.getByLabel('Time 1').fill('04:20');
  const read = '**/api/platform/dsps/*/backups';
  let land = () => {};
  const landing = new Promise<void>((resolve) => (land = resolve));
  await page.route(read, async (route) => {
    await landing;
    await route.continue();
  });
  const reading = page.waitForRequest(read);
  await summit.getByRole('button', { name: 'Save', exact: true }).click();
  await reading;
  await expect(summit.getByRole('button', { name: 'Saving…' })).toHaveCount(0);
  await expect(summit.getByText('Every day at 4:20 AM')).toBeVisible();
  await expect(summit.locator('.backups-runs').getByText('Tomorrow, 4:20 AM')).toBeVisible();
  const landed = page.waitForResponse(read);
  land();
  await landed;
  await page.unroute(read);
  await expect(summit.getByText('Every day at 4:20 AM')).toBeVisible();
});
