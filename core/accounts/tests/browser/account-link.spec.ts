import { test, expect, login, demo, openDsp } from '../../../shell/tests/support/fixtures.js';

test('a platform owner links their account at a DSP, and views that DSP as themselves', async ({
  page,
}) => {
  await login(page);
  await page.getByRole('link', { name: 'Settings', exact: true }).click();
  await page.getByRole('tab', { name: 'DSP account', exact: true }).click();
  const panel = page.getByRole('region', { name: 'DSP account' });
  await panel.getByRole('button', { name: 'Link account', exact: true }).click();
  const dialog = page.getByRole('dialog', { name: 'Link account' });
  await dialog.getByLabel('DSP').selectOption({ label: 'Northline Logistics' });
  await dialog.getByLabel('Email').fill('member@dispatch.test');

  // A wrong password says so, and leaves what was typed to try again.
  await dialog.getByLabel('Password').fill('not-the-password-at-all');
  await dialog.getByRole('button', { name: 'Link', exact: true }).click();
  await expect(dialog.getByText('The email or password is incorrect.')).toBeVisible();
  await expect(dialog.getByLabel('Email')).toHaveValue('member@dispatch.test');

  await dialog.getByLabel('Password').fill(demo.password);
  await dialog.getByRole('button', { name: 'Link', exact: true }).click();
  await expect(dialog).toHaveCount(0);
  await expect(panel.getByText('Jordan Ellis', { exact: true })).toBeVisible();
  await expect(panel.getByText('Northline Logistics')).toBeVisible();
  await expect(panel.getByRole('button', { name: 'Link account' })).toHaveCount(0);

  // Their own DSP opens as them, shown to its team as there; another as the platform owner.
  const viewing = page.getByRole('region', { name: 'DSP viewing mode' });
  await page.getByRole('link', { name: 'DSPs', exact: true }).click();
  const present = page.waitForResponse(
    (response) =>
      new URL(response.url()).pathname === '/api/dsp/presence' && response.status() === 200,
  );
  await openDsp(page, 'Northline Logistics');
  await expect(viewing).toContainText('Viewing Northline Logistics as Jordan Ellis');
  await present;
  const account = page.getByRole('button', { name: 'Account menu', exact: true });
  await expect(account).toContainText('Jordan Ellis');
  await expect(account).toContainText('Member');
  // The drawer, which stands in for the banner on a phone, says the same.
  const desktop = page.viewportSize()!;
  await page.setViewportSize({ width: 390, height: 844 });
  await page.getByRole('button', { name: 'Open navigation' }).click();
  await expect(viewing).toContainText('Viewing Northline Logistics as Jordan Ellis');
  await page.setViewportSize(desktop);
  await viewing.getByRole('button', { name: 'Exit view', exact: true }).click();
  await openDsp(page, 'Summit Delivery');
  await expect(viewing).toContainText('Viewing Summit Delivery as Platform Owner');
  await viewing.getByRole('button', { name: 'Exit view', exact: true }).click();

  await page.getByRole('link', { name: 'Settings', exact: true }).click();
  await page.getByRole('tab', { name: 'DSP account', exact: true }).click();
  await panel.getByRole('button', { name: 'Unlink', exact: true }).click();
  await expect(panel.getByRole('button', { name: 'Link account', exact: true })).toBeVisible();
  await expect(panel.getByText('Jordan Ellis')).toHaveCount(0);
});
