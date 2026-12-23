import {
  test,
  expect,
  demo,
  login,
  askingFirst,
  atHome,
} from '../../../core/shell/tests/support/fixtures.js';
import type { DspView } from '../../../core/accounts/api/index.js';

test('startup reads the session while the address is still loading', async ({ page }) => {
  let release!: () => void;
  const held = new Promise<void>((resolve) => {
    release = resolve;
  });
  await page.route('**/api/site', async (route) => {
    await held;
    await route.continue();
  });
  const session = page.waitForRequest('**/api/session');
  try {
    await page.goto('/');
    await session;
  } finally {
    release();
  }
  await expect(page.getByRole('heading', { name: 'Sign in', exact: true })).toBeVisible();
});

test('startup asks for the address and the session once each, before its scripts have come', async ({
  page,
}) => {
  const asked: string[] = [];
  page.on('request', (request) => {
    const { pathname } = new URL(request.url());
    if (pathname === '/api/site' || pathname === '/api/session') asked.push(pathname);
  });
  let release!: () => void;
  const held = new Promise<void>((resolve) => {
    release = resolve;
  });
  await page.route(/\.(?:js|tsx?)(?:\?|$)/, async (route) => {
    await held;
    await route.continue();
  });
  try {
    await page.goto('/', { waitUntil: 'commit' });
    await expect.poll(() => asked.toSorted()).toEqual(['/api/session', '/api/site']);
  } finally {
    release();
  }
  await expect(page.getByRole('heading', { name: 'Sign in', exact: true })).toBeVisible();
  expect(asked).toHaveLength(2);
});

test('someone signed in opens a page of their DSP from the answers it came with, saying only that they did', async ({
  page,
}) => {
  const first = ['/api/dsp/settings', '/api/session', '/api/session/dsp', '/api/site'];
  let asked: string[] = [];
  page.on('request', (request) => {
    const { pathname } = new URL(request.url());
    if (first.includes(pathname)) asked.push(pathname);
  });
  const reopen = async () => {
    asked = [];
    await page.reload();
    await expect(page.getByRole('heading', { level: 1, name: 'Profile' })).toBeVisible();
  };
  await login(page, demo.member);
  await atHome(page);
  await page.getByRole('button', { name: 'Settings', exact: true }).click();
  await page.getByRole('link', { name: 'Profile', exact: true }).click();
  await expect(page.getByRole('heading', { level: 1, name: 'Profile' })).toBeVisible();
  // Those a busy server hasn't in time are asked for, so another try is given.
  await expect(async () => {
    await reopen();
    expect(asked).toEqual(['/api/session/dsp']);
  }).toPass();
  // Whoever signs in next in this same page finds nothing of them in it.
  await expect(page.locator('#first-answers')).toHaveCount(0);
  // A page that came without them asks for each once.
  await askingFirst(page);
  await reopen();
  await expect.poll(() => asked.toSorted()).toEqual(first);
});

test('a DSP shown from its page is taken down when the server refuses to open it', async ({
  page,
}) => {
  await login(page, demo.member);
  await atHome(page);
  let refuse = () => {};
  await page.route('**/api/session/dsp', async (route) => {
    await new Promise<void>((resolve) => (refuse = resolve));
    await route.fulfill({ status: 403, json: { error: 'csrf_required' } });
  });
  // Its page alone can show it before the server answers.
  await expect(async () => {
    await page.reload();
    await atHome(page);
  }).toPass();
  refuse();
  const retry = page.getByRole('button', { name: 'Retry connection' });
  await expect(retry).toBeVisible();
  await expect(page.locator('html')).not.toHaveAttribute('data-app-ready');
  await page.unroute('**/api/session/dsp');
  await retry.click();
  await atHome(page);
});

test('a DSP changed since its page was served opens again as it is now', async ({ page }) => {
  await login(page, demo.member);
  await atHome(page);
  let opened = 0;
  await page.route('**/api/session/dsp', async (route) => {
    const response = await route.fetch();
    const view = (await response.json()) as DspView;
    // Another view than the page's, once: nothing the page asks for is refused, to reopen it.
    const token = ++opened === 1 ? `${view.token}0` : view.token;
    await route.fulfill({ response, json: { ...view, token } satisfies DspView });
  });
  await page.reload();
  await expect.poll(() => opened).toBe(2);
  await atHome(page);
});

test('an idle dashboard renews an expired presence view once and signs out when its session expires', async ({
  page,
  dispatch,
}) => {
  const member = await dispatch.client(demo.member);
  const dsp = member.session.dsps[0];
  let opened = 0,
    refused = 0,
    accepted = 0;
  page.on('response', (response) => {
    const path = new URL(response.url()).pathname;
    if (path === '/api/session/dsp' && response.status() === 200) opened++;
    if (path === '/api/dsp/presence' && response.request().postDataJSON().state !== 'gone') {
      if (response.status() === 409) refused++;
      if (response.status() === 200) accepted++;
    }
  });
  await page.clock.install();
  await login(page, demo.member);
  await atHome(page);
  await expect.poll(() => accepted).toBeGreaterThan(0);
  await expect.poll(() => opened).toBe(1);
  dispatch.database('data/platform/accounts.sqlite', (db) =>
    db.prepare('UPDATE dsps SET revision=revision+1 WHERE id=?').run(dsp.id),
  );
  await page.clock.runFor(35_000);
  await expect.poll(() => opened).toBe(2);
  await expect.poll(() => accepted).toBeGreaterThan(1);
  await page.clock.runFor(35_000);
  expect(refused).toBe(1);
  dispatch.people(dsp.id, (db) => db.exec('UPDATE sessions SET expires_at=0'));
  await page.clock.runFor(35_000);
  await expect(page.getByRole('heading', { name: 'Sign in', exact: true })).toBeVisible();
});
