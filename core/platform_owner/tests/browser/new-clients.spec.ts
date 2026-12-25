import { test, expect, asksToClose, login } from '../../../shell/tests/support/fixtures.js';
import { capturedMail } from '../../../shell/tests/support/mail-support.js';
import type { BrowserUpdate } from '../../../server/tests/support/update.js';
import type { DemoRequest } from '../../api/index.js';
import { asked, delivered, email as answer, fromSite } from '../support/demo-requests.js';

test('New Clients opens a request beside its list, keeps a status it is given, shows the same requests as a board, and deletes one', async ({
  page,
  dispatch: f,
}) => {
  await fromSite(f, asked('a'));
  // An address may hold what a link reads as its own: here, a subject.
  const email = 'luis?subject=x@ironwood.example';
  await fromSite(
    f,
    asked('b', { name: 'Luis Carrasco', email, dsp: 'Ironwood Parcel', message: '' }),
  );
  await login(page);
  const sidebar = page.getByRole('link', { name: /New Clients/ });
  await expect(sidebar.getByLabel('2 new')).toBeVisible();
  await sidebar.click();

  // The newest is open beside the list until another is chosen, and the link that writes to its
  // address takes the address whole.
  const newest = page.getByRole('region', { name: 'Luis Carrasco' });
  const reply = new URL((await newest.getByRole('link', { name: email }).getAttribute('href'))!);
  expect([decodeURIComponent(reply.pathname), reply.search]).toEqual([email, '']);
  await page.getByRole('button', { name: /Maria Alvarez/ }).click();
  const open = page.getByRole('region', { name: 'Maria Alvarez' });
  await expect(open.getByText(asked('a').message)).toBeVisible();

  // A status shows at once, in the request, its row, the counts and the sidebar, and is kept.
  await open.getByLabel('Status').selectOption('Demo booked');
  const counts = page.getByRole('group', { name: 'Requests by status' });
  await expect(counts.getByRole('button', { name: '1 Demo booked' })).toBeVisible();
  await expect(sidebar.getByLabel('1 new')).toBeVisible();
  await page.reload();
  await expect(
    page.getByRole('region', { name: 'Maria Alvarez' }).getByLabel('Status'),
  ).toHaveValue('demo');

  // The board holds each under its status, with no request open over it, and stays the view
  // after a reload.
  await page.getByRole('button', { name: 'Board' }).click();
  const booked = page.getByRole('region', { name: 'Demo booked' });
  await expect(booked.getByRole('button', { name: /Maria Alvarez/ })).toBeVisible();
  await expect(page.getByRole('dialog')).toHaveCount(0);
  await page.reload();
  await expect(
    page
      .getByRole('region', { name: 'New', exact: true })
      .getByRole('button', { name: /Luis Carrasco/ }),
  ).toBeVisible();
  await booked.getByRole('button', { name: /Maria Alvarez/ }).click();
  const sheet = page.getByRole('dialog', { name: 'Maria Alvarez' });
  await expect(sheet).toBeVisible();

  // Deleting asks first, then the request is gone from the board and nothing stays open.
  await sheet.getByRole('button', { name: 'Delete' }).click();
  await page
    .getByRole('dialog', { name: 'Delete this request?' })
    .getByRole('button', { name: 'Delete', exact: true })
    .click();
  await expect(page.getByText('Request deleted', { exact: true })).toBeVisible();
  await expect(page.getByRole('dialog')).toHaveCount(0);
  await expect(page.getByRole('button', { name: /Maria Alvarez/ })).toHaveCount(0);
});

test('New Clients keeps the conversation of a request: the owner replies from the page, and their answer arrives unread', async ({
  page,
  dispatch: f,
}) => {
  await fromSite(f, asked('a'));
  await fromSite(f, asked('b', { name: 'Luis Carrasco', dsp: 'Ironwood Parcel', message: '' }));
  await login(page);
  const sidebar = page.getByRole('link', { name: /New Clients/ });
  await sidebar.click();
  const row = page.getByRole('button', { name: /Maria Alvarez/ });
  await row.click();
  const open = page.getByRole('region', { name: 'Maria Alvarez' });
  const box = open.getByLabel('Reply to Maria');
  const send = open.getByRole('button', { name: 'Send' });

  // What is written and not sent is still there after a look at another request.
  await expect(send).toBeDisabled();
  await box.fill('Hi Maria, does Thursday at 2 PM work?');
  await page.getByRole('button', { name: /Luis Carrasco/ }).click();
  await expect(
    page.getByRole('region', { name: 'Luis Carrasco' }).getByLabel(/Reply to/),
  ).toHaveValue('');
  await row.click();
  await expect(box).toHaveValue('Hi Maria, does Thursday at 2 PM work?');

  // The server's answer to the reply is held back until the conversation, read again, holds the
  // reply itself, with its time: the page shows it once, not beside the one it showed as sent.
  let answered = () => {};
  const held = new Promise<void>((resolve) => (answered = resolve));
  await page.route('**/api/platform/demo-requests/*/reply', async (route) => {
    const response = await route.fetch();
    await held;
    await route.fulfill({ response });
  });
  const kept = page.waitForResponse(
    (response) => response.request().method() === 'POST' && response.url().endsWith('/reply'),
  );
  // Sent, it is in the conversation as the owner's own, the box is empty, the request has been
  // contacted, and its row says what was last written.
  await send.click();
  await expect(box).toHaveValue('');
  const said = open.getByRole('article').filter({ hasText: 'Hi Maria, does Thursday' });
  await expect(said.getByText('You', { exact: true })).toBeVisible();
  await page.evaluate(() => window.dispatchEvent(new Event('online')));
  await expect(said.locator('header')).toHaveText(/^You.*\d/);
  answered();
  await kept;
  await expect(said.getByText('You', { exact: true })).toBeVisible();
  await expect(open.getByLabel('Status')).toHaveValue('contacted');
  await expect(row).toContainText('You: Hi Maria, does Thursday at 2 PM work?');
  await expect(sidebar.getByLabel('1 new')).toBeVisible();

  // Their answer arrives while the owner is elsewhere: the request waits on them again, until
  // opening it reads the answer, under their name.
  const sent = (await capturedMail(f.root, asked('a').email)) as unknown as { replyTo: string };
  await page.getByRole('button', { name: /Luis Carrasco/ }).click();
  await delivered(f, sent.replyTo, answer('Thursday works. Can my ops manager join?', 'answer-1'));
  await page.reload();
  await expect(sidebar.getByLabel('2 new')).toBeVisible();
  await expect(row).toContainText('Thursday works. Can my ops manager join?');
  // It is at the top of the list, above a request that came later.
  await expect(page.locator('.client-list li').first()).toContainText('Maria Alvarez');
  await row.click();
  const theirs = open.getByRole('article').filter({ hasText: 'Thursday works.' });
  await expect(theirs.getByText('Maria Alvarez')).toBeVisible();
  await expect(sidebar.getByLabel('1 new')).toBeVisible();
});

test('a reply half written on New Clients keeps a page that could not load from reloading into a newer build', async ({
  page,
  dispatch: f,
}) => {
  await fromSite(f, asked('a'));
  await page.clock.install();
  let ready = false;
  await page.route('**/api/browser-update', (route) =>
    route.fulfill({ json: { build: 'e'.repeat(64), ready } satisfies BrowserUpdate }),
  );
  await login(page);
  const sidebar = page.getByRole('link', { name: /New Clients/ });
  await sidebar.click();
  const open = page.getByRole('region', { name: 'Maria Alvarez' });
  const box = open.getByLabel('Reply to Maria');
  await box.fill('Hi Maria, does Thursday');

  // The release took the scripts of the pages not opened yet: the page says so, and the reply is
  // still there on the way back.
  ready = true;
  await page.route('**/assets/*.js', (route) => route.fulfill({ status: 404 }));
  await page.getByRole('link', { name: 'Audit log', exact: true }).click();
  await expect(page.getByRole('button', { name: 'Reload page', exact: true })).toBeVisible();
  await sidebar.click();
  await expect(box).toHaveValue('Hi Maria, does Thursday');
  expect(await asksToClose(page)).toBe(true);

  // The answer to a change may be older than what the page shows: a request it's without stays,
  // as it was, with the reply.
  await page.route('**/api/platform/demo-requests/*/status', (route) =>
    route.fulfill({ json: [] satisfies DemoRequest[] }),
  );
  await open.getByLabel('Status').selectOption('Contacted');
  await expect(open.getByLabel('Status')).toHaveValue('new');
  await expect(box).toHaveValue('Hi Maria, does Thursday');

  // Its request deleted in another tab while this one shows another page, it holds nothing back
  // once New Clients opens again.
  const clients = page.url();
  await page.getByRole('link', { name: 'DSPs', exact: true }).click();
  await expect(page.getByRole('heading', { name: 'DSPs', exact: true })).toBeVisible();
  const other = await page.context().newPage();
  await other.goto(clients);
  await other.getByRole('button', { name: 'Delete' }).click();
  await other
    .getByRole('dialog', { name: 'Delete this request?' })
    .getByRole('button', { name: 'Delete', exact: true })
    .click();
  await expect(other.getByText('Request deleted')).toBeVisible();
  expect(await asksToClose(page)).toBe(true);
  await page.clock.fastForward(60_000);
  await sidebar.click();
  await expect(page.getByText('No requests yet')).toBeVisible();
  expect(await asksToClose(page)).toBe(false);
});
