import http from 'node:http';
import { test as base, expect, signIn } from '../../../shell/tests/support/fixtures.js';
import { until } from '../../../shell/tests/support/support.js';

// A synthetic mail worker the test can make fail, and a fresh platform that delivers through it.
const test = base.extend<{ mailWorker: { url: string; reject: boolean } }>({
  mailWorker: async ({}, use) => {
    const worker = { url: '', reject: true };
    const server = http.createServer(async (req, res) => {
      for await (const _chunk of req) {
        /* drain the synthetic message */
      }
      res.writeHead(worker.reject ? 502 : 200, { 'content-type': 'application/json' });
      res.end(JSON.stringify(worker.reject ? { error: 'email_delivery_failed' } : { ok: true }));
    });
    await new Promise<void>((resolve) => server.listen(0, '127.0.0.1', resolve));
    worker.url = `http://127.0.0.1:${(server.address() as { port: number }).port}/send`;
    try {
      await use(worker);
    } finally {
      await new Promise<void>((resolve) => server.close(() => resolve()));
    }
  },
  dispatchOptions: async ({ mailWorker }, use) => {
    await use({
      seed: false,
      env: {
        DISPATCH_DEV_MAIL_MODE: 'cloudflare',
        DISPATCH_DEV_MAIL_WORKER_URL: mailWorker.url,
        DISPATCH_DEV_MAIL_WORKER_TOKEN: 'synthetic-private-diagnostics-mail-token',
      },
    });
  },
});

test('owner diagnostics shows pending mail, a failed delivery, and later recovery', async ({
  page,
  dispatch: f,
  mailWorker,
}) => {
  await page.clock.install();
  const errors: string[] = [];
  page.on('pageerror', (error) => errors.push(error.message));
  page.on('console', (message) => {
    // The initial anonymous session probe is expected to return 401.
    if (message.type() === 'error' && !/401.*Unauthorized/.test(message.text()))
      errors.push(message.text());
  });
  const owner = await f.client();
  await owner.post('/api/platform/dsps', { ownerEmail: 'diagnostics@example.test' });
  await until(
    async () => (await owner.read('/api/platform/health')).mail.lastError === 'email_http_502',
  );
  await page.setViewportSize({ width: 1440, height: 1000 });
  await page.goto('/');
  await expect(page).toHaveTitle('Dispatch');
  // The page's sign-in stands for the account's first since sign-in notices began, so the
  // only mail is the invitation this test follows.
  f.database('data/platform/accounts.sqlite', (db) =>
    db.prepare('UPDATE users SET browser_notices_at=NULL').run(),
  );
  await signIn(page);
  await page.getByRole('link', { name: 'Diagnostics', exact: true }).click();
  await page.getByRole('tab', { name: /^Email/ }).click();
  const mail = page.getByRole('region', { name: 'Email delivery', exact: true });
  const field = (label: string) =>
    mail.getByText(label, { exact: true }).locator('..').locator('dd');
  await expect(field('Pending')).toHaveText('1');
  await expect(mail).toContainText('The mail service returned HTTP 502.');
  f.database('data/platform/accounts.sqlite', (db) =>
    db.prepare("UPDATE outbox SET attempts=4,available_at=0 WHERE status='pending'").run(),
  );
  // The mail worker still runs on real time. Advance only the dashboard's polling
  // after the actual backend state changed; do not fabricate a delivery result.
  await until(async () => (await owner.read('/api/platform/health')).mail.failed === 1);
  await page.clock.fastForward(10000);
  await expect(field('Failed')).toHaveText('1');
  await expect(field('Pending')).toHaveText('0');
  const message = mail.getByRole('row').filter({ hasText: 'diagnostics@example.test' });
  await expect(message).toContainText('Owner invitation');
  await expect(message).toContainText('Not delivered');
  await expect(message.getByRole('button', { name: 'Discard', exact: true })).toBeVisible();
  await page.setViewportSize({ width: 390, height: 844 });
  await expect(mail).toBeVisible();
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(
    true,
  );
  mailWorker.reject = false;
  await owner.post('/api/platform/dsps', { ownerEmail: 'recovered@example.test' });
  await until(async () => !!(await owner.read('/api/platform/health')).mail.lastSuccessAt);
  await page.clock.fastForward(10000);
  await expect(field('Last delivered')).not.toHaveText('—');
  await expect(mail.getByRole('alert')).toHaveCount(0);
  await expect(field('Failed')).toHaveText('1'); // Previous failures remain accounted for.
  // Retrying hands the failed invitation back to the mailer, which now delivers it.
  await page.setViewportSize({ width: 1440, height: 1000 });
  await message.getByRole('button', { name: 'Retry', exact: true }).click();
  await expect(field('Failed')).toHaveText('0');
  await until(async () => {
    const messages = await owner.read('/api/platform/mail');
    return messages.some(
      (message: { recipient: string; status: string }) =>
        message.recipient === 'diagnostics@example.test' && message.status === 'sent',
    );
  });
  await page.clock.fastForward(10000);
  await expect(message).toContainText('Sent');
  await page.getByRole('link', { name: 'Audit log', exact: true }).click();
  await expect(page.getByRole('main')).toContainText(
    'retried an email to diagnostics@example.test',
  );
  expect(errors).toEqual([]);
  await expect(page.locator('vite-error-overlay')).toHaveCount(0);
});
