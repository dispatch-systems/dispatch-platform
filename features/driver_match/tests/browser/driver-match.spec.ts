import { test, expect, login, openDsp } from '../../../../core/shell/tests/support/fixtures.js';
import { seedDriverMatch } from '../support/driver-match.js';

test('Driver Match asks who might be listed twice and makes them one person', async ({
  page,
  dispatch,
}) => {
  const dsp = await seedDriverMatch(dispatch);
  await login(page);
  await openDsp(page, 'Northline Logistics');
  // Its page is in Settings, under Features, not in the app's sidebar, and counts three pairs,
  // a login that only shares its name with someone, and a second surname to confirm.
  const app = page.getByRole('navigation', { name: 'Primary navigation' });
  await expect(app.getByRole('link', { name: /^Driver Match/ })).toHaveCount(0);
  await app.getByRole('button', { name: 'Settings', exact: true }).click();
  const link = page
    .getByRole('navigation', { name: 'Settings', exact: true })
    .getByRole('group', { name: 'Features' })
    .getByRole('link', { name: /^Driver Match/ });
  await expect(link).toContainText('5');
  // A link to where it was, a tab of Settings, opens it, Settings' sidebar beside it.
  await page.goto(`/#dsp/${dsp.id}/settings?tab=driver-match`);
  await expect(page).toHaveURL(new RegExp(`#dsp/${dsp.id}/driver-match$`));
  await expect(link).toHaveAttribute('aria-current', 'page');
  await expect(page.getByText('5 to check', { exact: true })).toBeVisible();
  // Everyone shows as a list until someone picks cards.
  const people = page.getByRole('region', { name: 'People' });
  const row = (name: string) => people.getByRole('row').filter({ hasText: name });
  const check = (name: string) => row(name).getByRole('button', { name: 'Check', exact: true });
  const dialog = page.getByRole('dialog', { name: /Same person\?/ });

  await check('Ben Collins').click();
  await expect(dialog).toContainText('Ben is short for Benjamin');
  await expect(dialog).toContainText('Likely the same');
  await dialog.getByRole('button', { name: 'Same person', exact: true }).click();
  await expect(
    page.getByText('Benjamin Collins and Ben Collins are now one person', { exact: true }),
  ).toBeVisible();
  await expect(link).toContainText('4');
  await dialog.getByRole('button', { name: 'Close dialog' }).click();
  // Two people kept apart.
  await check('Drew S.').click();
  await expect(dialog).toContainText('Not sure');
  await dialog.getByRole('button', { name: 'Different people', exact: true }).click();
  await expect(page.getByText(/are kept as different people$/)).toBeVisible();
  await expect(link).toContainText('3');
  await dialog.getByRole('button', { name: 'Close dialog' }).click();
  // A name written another way is confirmed the same way.
  await check('Quinn Foster').click();
  await expect(dialog).toContainText('Similar name');
  await dialog.getByRole('button', { name: 'Same person', exact: true }).click();
  await expect(link).toContainText('2');
  await dialog.getByRole('button', { name: 'Close dialog' }).click();
  await expect(check('Quinn Foster')).toHaveCount(0);
  // A login joins nobody by the name its member wrote: whoever manages Driver Match decides.
  await check('Jordan Ellis').first().click();
  await dialog.getByRole('button', { name: 'Same person', exact: true }).click();
  await expect(link).toContainText('1');
  await dialog.getByRole('button', { name: 'Close dialog' }).click();
  await expect(check('Jordan Ellis')).toHaveCount(0);

  // Someone Amazon saw only long ago, whom Paycom doesn't list, has left and shows only under
  // Inactive; one Paycom has never heard of is missing from it.
  await expect(row('Taylor Brooks')).toBeVisible();
  await expect(row('Riley Quinn')).toHaveCount(0);
  const show = page.getByRole('group', { name: 'Show' });
  await show.getByRole('button', { name: /^Inactive/ }).click();
  await expect(row('Riley Quinn')).toContainText('Inactive');
  await expect(row('Taylor Brooks')).toHaveCount(0);
  await show.getByRole('button', { name: /^Not in every system/ }).click();
  await expect(row('Dmitri Volkov')).toContainText('Not in Paycom');
  // Someone still there can be merged with someone who left.
  await row('Dmitri Volkov')
    .getByRole('button', { name: /^Dmitri Volkov/ })
    .click();
  await page.getByRole('button', { name: 'Merge with…', exact: true }).click();
  const merging = page.getByRole('dialog', { name: 'Merge with Dmitri Volkov' });
  await merging.getByLabel('Search people').fill('riley');
  await expect(merging.getByRole('radio', { name: /^Riley Quinn/ })).toBeVisible();
  // Whoever is chosen can be merged only while they are listed.
  const merge = merging.getByRole('button', { name: 'Merge', exact: true });
  await expect(merge).toBeDisabled();
  await merging.getByRole('radio', { name: /^Riley Quinn/ }).check();
  await expect(merge).toBeEnabled();
  await merging.getByLabel('Search people').fill('collins');
  await expect(merging.getByRole('radio', { name: /^Riley Quinn/ })).toHaveCount(0);
  await expect(merge).toBeDisabled();
  await merging.getByRole('button', { name: 'Cancel', exact: true }).click();
  await page.getByRole('dialog').getByRole('button', { name: 'Close dialog' }).click();
  await show.getByRole('button', { name: /^All/ }).click();

  await page.getByLabel('Search people').fill('collins');
  await row('Benjamin Collins')
    .getByRole('button', { name: /^Benjamin Collins/ })
    .click();
  const sheet = page.getByRole('dialog');
  await expect(sheet).toContainText('Goes by Ben on Amazon');
  await expect(
    sheet.getByRole('listitem').filter({ hasText: 'confirmed as this person' }),
  ).toHaveCount(1);
  // A wrong link comes apart again.
  await sheet
    .locator('.driver-id')
    .filter({ hasText: 'Ben Collins' })
    .getByRole('button', { name: 'Split off', exact: true })
    .click();
  await page.getByRole('button', { name: 'Split off', exact: true }).last().click();
  await expect(page.getByText(/is now its own person/)).toBeVisible();
  await expect(sheet.locator('.driver-id')).toHaveCount(1);
  // A title says what the sources can't, and puts them under Management.
  // Chosen, it stays as chosen and can be chosen again while it saves.
  const giving = '**/role';
  let release = () => {};
  const held = new Promise<void>((resolve) => (release = resolve));
  await page.route(giving, async (route) => {
    await held;
    await route.continue();
  });
  const role = sheet.getByRole('combobox', { name: 'Role' });
  await role.selectOption('Dispatch');
  await expect(role.locator('option:checked')).toHaveText('Dispatch');
  await expect(role).toBeEnabled();
  release();
  await page.unroute(giving);
  await expect(page.getByText('Benjamin Collins is now Dispatch', { exact: true })).toBeVisible();
  // Chosen again while the first saves, it shows the last chosen, also once the first is saved
  // and read back while the second still saves, and the last chosen is the one saved.
  let first = () => {};
  let second = () => {};
  const firstHeld = new Promise<void>((resolve) => (first = resolve));
  const secondHeld = new Promise<void>((resolve) => (second = resolve));
  let gives = 0;
  await page.route(giving, async (route) => {
    gives += 1;
    if (gives === 1) await firstHeld;
    if (gives === 2) await secondHeld;
    await route.continue();
  });
  await role.selectOption('Driver');
  await role.selectOption('Helper');
  await expect(role.locator('option:checked')).toHaveText('Helper');
  const readBack = page.waitForResponse(
    (response) =>
      response.request().method() === 'GET' && /\/driver-match\/people\//.test(response.url()),
  );
  first();
  await readBack;
  await expect(role.locator('option:checked')).toHaveText('Helper');
  await role.selectOption('Dispatch');
  await expect(role.locator('option:checked')).toHaveText('Dispatch');
  second();
  await expect(page.getByText('Benjamin Collins is now Dispatch', { exact: true })).toBeVisible();
  await page.unroute(giving);
  await expect(role.locator('option:checked')).toHaveText('Dispatch');
  await sheet.getByRole('button', { name: 'Close dialog' }).click();
  await expect(row('Ben Collins')).toHaveCount(1);
  await show.getByRole('button', { name: /^Management/ }).click();
  await expect(row('Benjamin Collins')).toContainText('Dispatch');

  // Cards, once picked, are what this browser shows from then on.
  const card = (name: string) => people.getByRole('listitem').filter({ hasText: name });
  const views = page.getByRole('group', { name: 'View' });
  await views.getByRole('button', { name: 'Cards', exact: true }).click();
  await expect(card('Benjamin Collins')).toContainText('Dispatch');
  await page.reload();
  await expect(views.getByRole('button', { name: 'Cards', exact: true })).toHaveAttribute(
    'aria-pressed',
    'true',
  );
  await expect(people.getByRole('table')).toHaveCount(0);
  // Where the browser refuses to keep anything, the page still opens, as a list until cards
  // are picked.
  await page.addInitScript(() =>
    Object.defineProperty(window, 'localStorage', {
      get() {
        throw new DOMException('Storage is blocked.', 'SecurityError');
      },
    }),
  );
  await page.reload();
  await expect(people.getByRole('table')).toBeVisible();
  await views.getByRole('button', { name: 'Cards', exact: true }).click();
  await expect(card('Benjamin Collins')).toContainText('Dispatch');
});
