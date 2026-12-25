import type { Connection } from '../../../../core/collection/api/index.js';
import { test, expect, login, openDsp } from '../../../../core/shell/tests/support/fixtures.js';

test('Cortex credentials, verification, retest and disconnect stay scoped to its card', async ({
  page,
}) => {
  const errors: string[] = [];
  page.on('pageerror', (error) => errors.push(error.message));
  await login(page);
  await openDsp(page, 'Northline Logistics');
  await page
    .getByRole('navigation', { name: 'Primary navigation' })
    .getByRole('button', { name: 'Settings', exact: true })
    .click();
  await page
    .getByRole('navigation', { name: 'Settings', exact: true })
    .getByRole('link', { name: 'Connections', exact: true })
    .click();
  const cortex = page
    .getByRole('article')
    .filter({ has: page.getByRole('heading', { name: 'Cortex', exact: true }) });
  const paycom = page
    .getByRole('article')
    .filter({ has: page.getByRole('heading', { name: 'Paycom', exact: true }) });
  await expect(cortex.getByRole('button', { name: 'Connect Cortex' })).toBeVisible();
  await cortex.getByRole('button', { name: 'Connect Cortex' }).click();
  const dialog = page.getByRole('dialog', { name: 'Cortex credentials', exact: true });
  await expect(dialog.getByLabel('Client code')).toHaveCount(0);
  await expect(dialog.getByLabel('PIN 1')).toHaveCount(0);
  await dialog.getByLabel('Email address', { exact: true }).fill('fixture-cortex@example.test');
  await dialog.getByLabel('Password', { exact: true }).fill('invalid-password');
  await dialog.getByRole('button', { name: 'Save credentials' }).click();
  // A refused sign-in is said once, on the card, and the same after a reload.
  await expect(cortex.getByRole('status')).toHaveText('Error');
  await expect(page.getByRole('alert')).toHaveText('Cortex refused the sign-in');
  await expect(cortex.getByRole('alert')).toBeVisible();
  await page.reload();
  await expect(page.getByRole('alert')).toHaveText('Cortex refused the sign-in');
  await expect(cortex.getByRole('alert')).toBeVisible();
  // Its status stays a word on the line, not a box of its own.
  await expect(cortex.getByText('Error', { exact: true })).toHaveCSS('border-top-width', '0px');
  await cortex.getByRole('button', { name: 'Update credentials' }).click();
  await dialog.getByLabel('Email address', { exact: true }).fill('fixture-cortex@example.test');
  await dialog.getByLabel('Password', { exact: true }).fill('require-verification');
  await dialog.getByRole('button', { name: 'Save credentials' }).click();
  await expect(dialog).toHaveCount(0);
  await expect(cortex.getByRole('heading', { name: 'Finish signing in to Cortex' })).toBeVisible();
  // A wrong code is said until the connection moves on, as when its verification expires, also
  // when the connection can't be read just after.
  const state = (url: URL) => url.pathname === '/api/dsp/connections/cortex';
  const readAgain = () => page.evaluate(() => window.dispatchEvent(new Event('online')));
  for (const unread of [true, false]) {
    if (unread) await page.route(state, (route) => route.abort());
    await cortex.getByLabel('Verification code').fill('000000');
    await cortex.getByRole('button', { name: 'Verify', exact: true }).click();
    await expect(cortex.getByRole('alert')).toHaveText("That code didn't work");
    await page.unroute(state);
    await page.route(state, async (route) => {
      const connection = (await (await route.fetch()).json()) as Connection;
      await route.fulfill({
        json: {
          ...connection,
          status: 'error',
          error: 'verification_expired',
          updatedAt: new Date().toISOString(),
        } satisfies Connection,
      });
    });
    await readAgain();
    await expect(cortex.getByRole('alert')).toHaveText(
      'Verification expired before it was completed',
    );
    await page.unroute(state);
    await readAgain();
  }
  await cortex.getByLabel('Verification code').fill('123456');
  await cortex.getByRole('button', { name: 'Verify', exact: true }).click();
  await expect(cortex.getByRole('status')).toHaveText('Connected');
  await expect(paycom.getByRole('status')).toHaveText('Connected');
  await cortex.getByRole('button', { name: 'Test connection' }).click();
  await expect(cortex.getByRole('heading', { name: 'Finish signing in to Cortex' })).toBeVisible();
  await cortex.getByLabel('Verification code').fill('123456');
  await cortex.getByRole('button', { name: 'Verify', exact: true }).click();
  await expect(cortex.getByRole('status')).toHaveText('Connected');
  await page.setViewportSize({ width: 390, height: 844 });
  await expect(cortex.getByRole('button', { name: 'Disconnect', exact: true })).toBeVisible();
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(
    true,
  );
  await cortex.getByRole('button', { name: 'Disconnect', exact: true }).click();
  await page
    .getByRole('dialog', { name: 'Disconnect Cortex?' })
    .getByRole('button', { name: 'Disconnect', exact: true })
    .click();
  await expect(cortex.getByRole('button', { name: 'Connect Cortex' })).toBeVisible();
  await expect(paycom.getByRole('status')).toHaveText('Connected');
  expect(errors).toEqual([]);
});
