import {
  test,
  expect,
  demo,
  login,
  openDsp,
  atHome,
  atPage,
} from '../../../core/shell/tests/support/fixtures.js';
import { setDate } from '../../../features/timecard/tests/support/page.js';
import { capturedMail } from '../../../core/shell/tests/support/mail-support.js';
test('owner dashboard, search, workforce, timecards, connection verification and collection', async ({
  page,
  dispatch,
}) => {
  // HTTP previews over Tailscale have getRandomValues but no randomUUID.
  await page.addInitScript(() => {
    Object.defineProperty(Crypto.prototype, 'randomUUID', { value: undefined });
  });
  const owner = await dispatch.client();
  const dsp = owner.session.dsps.find((d: any) => d.name === 'Northline Logistics');
  await owner.select(dsp.id);
  await owner.post('/api/dsp/profile', {
    name: dsp.name,
    abbreviation: 'NLL',
    stationCode: 'DEMO1',
    timezone: 'America/Chicago',
  });
  await owner.select(dsp.id);
  const cortex = await owner.post('/api/dsp/connections/cortex', {
    username: 'fixture@example.test',
    password: 'fixture-password',
  });
  expect(cortex.status).toBe(200);
  const errors: string[] = [];
  page.on('pageerror', (error) => errors.push(error.message));
  await login(page);
  await expect(page.getByRole('heading', { name: 'DSPs', exact: true })).toBeVisible();
  const list = page.getByRole('region', { name: 'DSPs', exact: true });
  await expect(list.getByRole('button', { name: /Northline Logistics/ })).toBeVisible();
  await page.getByLabel('Search DSPs').fill('Summit');
  await expect(list.getByRole('button', { name: /Summit Delivery/ })).toBeVisible();
  await expect(list.getByRole('button', { name: /Northline Logistics/ })).toHaveCount(0);
  await page.getByLabel('Search DSPs').fill('');
  await list.getByRole('button', { name: /Northline Logistics/ }).click();
  const pane = page.getByRole('region', { name: 'Northline Logistics', exact: true });
  await expect(pane.getByRole('tab', { name: 'Features', exact: true })).toHaveAttribute(
    'aria-selected',
    'true',
  );
  await pane.getByRole('button', { name: 'View', exact: true }).click();
  await atHome(page);
  await page.getByRole('link', { name: 'Timecard', exact: true }).click();
  await page.getByRole('tab', { name: 'Employees', exact: true }).click();
  await expect(page.getByRole('button', { name: 'Avery Morgan' })).toBeVisible();
  await page.getByLabel('Search employees').fill('Avery');
  await expect(page.getByLabel('Employee directory').getByRole('button')).toHaveCount(1);
  await page.getByRole('button', { name: 'Avery Morgan' }).click();
  await expect(page.getByRole('table', { name: 'Employee timecard', exact: true })).toBeVisible();
  await expect(page.getByLabel('Search employees')).toBeVisible();
  await page.getByRole('tab', { name: 'Timecard', exact: true }).click();
  await expect(page.getByRole('button', { name: /View punches for/ })).toHaveCount(12);
  await page
    .getByRole('button', { name: /View punches for/ })
    .first()
    .click();
  await expect(page.getByRole('dialog')).toContainText('08:00');
  await page.getByLabel('Close dialog').click();
  await page
    .getByRole('navigation', { name: 'Primary navigation' })
    .getByRole('button', { name: 'Settings', exact: true })
    .click();
  await page
    .getByRole('navigation', { name: 'Settings', exact: true })
    .getByRole('link', { name: 'Connections', exact: true })
    .click();
  await page
    .getByRole('article')
    .filter({ has: page.getByRole('heading', { name: 'Paycom', exact: true }) })
    .getByRole('button', { name: 'Update credentials' })
    .click();
  // The demo DSP signs in: on past that way's check of the security questions, to its login.
  for (const step of ['Connect Paycom', 'Check your security questions'])
    await page
      .getByRole('dialog', { name: step, exact: true })
      .getByRole('button', { name: 'Next' })
      .click();
  await page.getByLabel('Client code').fill('DEMO1');
  await page.getByLabel('Username', { exact: true }).fill('test-user');
  await page.getByLabel('Password', { exact: true }).fill('require-verification');
  for (const number of [1, 2, 3, 4, 5]) {
    const field = page.getByLabel(`PIN #${number}`, { exact: true });
    await expect(field).toHaveAttribute('type', 'password');
    await field.fill(`test-pin-${number}`);
  }
  await page.getByRole('button', { name: 'Connect', exact: true }).click();
  await expect(page.getByRole('dialog')).toHaveCount(0);
  await page.getByLabel('Verification code').fill('123456');
  await page.getByRole('button', { name: 'Verify', exact: true }).click();
  await expect(page.getByText('Paycom needs your verification')).toHaveCount(0);
  // Back slides the app's sidebar in again.
  await page.getByRole('complementary').getByRole('button', { name: 'Back', exact: true }).click();
  await page
    .getByRole('navigation', { name: 'Primary navigation' })
    .getByRole('link', { name: 'Timecard', exact: true })
    .click();
  // A completed first week supplies seven daily records for each of the twelve employees.
  await setDate(page, '2026-01-17');
  await page.getByRole('button', { name: 'Sync now', exact: true }).click();
  await expect(page.getByRole('status', { name: 'Paycom sync', exact: true })).toContainText(
    'Paycom synced',
    {
      timeout: 15000,
    },
  );
  await expect(page.getByRole('status', { name: 'Flex sync', exact: true })).toContainText(
    'Flex synced',
    { timeout: 15000 },
  );
  await page.getByRole('button', { name: 'Exit view', exact: true }).click();
  await page.getByRole('link', { name: 'Diagnostics', exact: true }).click();
  // Overview links to the source's newest run, which arrives expanded.
  await page.getByRole('button', { name: /^Open .*Paycom/ }).click();
  await expect(page.getByRole('tab', { name: /^Collections/ })).toHaveAttribute(
    'aria-selected',
    'true',
  );
  expect(new URL(page.url()).hash).toContain('run=job_');
  const history = page.getByRole('region', { name: 'Collection performance history' });
  await expect(history).toContainText('Median collection time');
  await expect(history).toContainText('Full runs measured');
  await expect(history).toContainText('Needs 5 full runs');
  const collections = page.getByRole('region', { name: 'Platform collections' });
  await expect(collections.getByRole('region', { name: 'Attempt 1', exact: true })).toContainText(
    '12 employees · 84 daily records',
  );
  await expect(collections).toContainText('Queue wait');
  await expect(collections).toContainText('Not sampled');
  await expect(collections).toContainText('Where the time went');
  expect(errors).toEqual([]);
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(
    true,
  );
});
test('member lands in own DSP, cannot see privileged navigation, mobile drawer works', async ({
  page,
}) => {
  await login(page, 'member@dispatch.test');
  await atHome(page);
  await expect(page.getByRole('region', { name: 'DSP viewing mode' })).toHaveCount(0);
  // Timecard's code is held until the drawer is opened again.
  let release!: () => void;
  const released = new Promise<void>((resolve) => {
    release = resolve;
  });
  await page.route('**/assets/*.js', async (route) => {
    await released;
    await route.fallback();
  });
  const menu = page.getByRole('button', { name: 'Open navigation' });
  const drawer = page.getByRole('dialog', { name: 'Navigation', exact: true });
  // The drawer opens wherever the menu button replaces the sidebar: up to 980px wide.
  for (const width of [900, 390]) {
    await page.setViewportSize({ width, height: 844 });
    await menu.click();
    await expect(drawer).toBeVisible();
    for (const name of ['DSPs', 'Diagnostics', 'Agents', 'Audit log', 'Team & Roles'])
      await expect(page.getByRole('link', { name, exact: true })).toHaveCount(0);
    await page.getByRole('link', { name: 'Timecard', exact: true }).click();
    await expect(drawer).toHaveCount(0);
  }
  // Opened again before the page it was closed for is there, it stays as that one comes.
  await menu.click();
  release();
  await expect(page).toHaveTitle('Timecard · Dispatch');
  await expect(drawer).toBeVisible();
  await page.keyboard.press('Escape');
  await page.getByRole('tab', { name: 'Employees', exact: true }).click();
  await expect(page.getByLabel('Search employees')).toBeVisible();
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(
    true,
  );
  // Widening the window past the drawer's width closes it, and the page works again.
  await menu.click();
  await page.setViewportSize({ width: 1280, height: 844 });
  await expect(drawer).toHaveCount(0);
  await page.getByLabel('Search employees').click();
});

test('a link followed the moment a DSP opens keeps its view', async ({ page }) => {
  await login(page);
  // The instant the DSP's view arrives, before the page has drawn it, follow a link within
  // the DSP: the address changes while the view is admitted but not yet shown.
  await page.evaluate(() => {
    const fetch = window.fetch.bind(window);
    window.fetch = async (...args: Parameters<typeof fetch>) => {
      const response = await fetch(...args);
      const url = args[0] instanceof Request ? args[0].url : String(args[0]);
      if (!url.endsWith('/api/session/dsp')) return response;
      const json = response.json.bind(response);
      response.json = async () => {
        const value = await json();
        location.hash = location.hash.replace(/\/[^/?]*(\?.*)?$/, '/settings');
        return value;
      };
      return response;
    };
  });
  await openDsp(page, 'Northline Logistics');
  await expect(page).toHaveURL(/#dsp\/[^/]+\/settings$/);
  await expect(
    page
      .getByRole('navigation', { name: 'Settings', exact: true })
      .getByRole('link', { name: 'Profile', exact: true }),
  ).toHaveAttribute('aria-current', 'page');
  await expect(page.getByRole('button', { name: 'Retry connection' })).toHaveCount(0);
});

test('the mobile drawer stays open while the DSP behind it finishes loading', async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await login(page);
  let release = () => {};
  const held = new Promise<void>((resolve) => (release = resolve));
  await page.route('**/api/session/dsp', async (route) => {
    await held;
    await route.continue();
  });
  await openDsp(page, 'Northline Logistics');
  await page.getByRole('button', { name: 'Open navigation' }).click();
  const settings = page
    .getByRole('navigation', { name: 'Primary navigation' })
    .getByRole('button', { name: 'Settings', exact: true });
  await expect(settings).toBeVisible();
  const opened = page.waitForResponse((response) => response.url().endsWith('/api/session/dsp'));
  release();
  await opened;
  await expect(page.getByRole('link', { name: 'Timecard', exact: true })).toBeVisible();
  await expect(settings).toBeVisible();
  await settings.click();
  // Settings' pages take the drawer's place, the drawer staying open; opening one closes it.
  const pages = page.getByRole('navigation', { name: 'Settings', exact: true });
  await pages.getByRole('link', { name: 'Profile', exact: true }).click();
  await expect(page.getByRole('heading', { level: 1, name: 'Profile' })).toBeVisible();
  await expect(page.getByRole('link', { name: 'Audit log', exact: true })).toHaveCount(0);
  await expect(pages).toBeHidden();
});

test('the app marks the page it has drawn, and none while a DSP opens', async ({ page }) => {
  await login(page);
  await atPage(page, 'platform:dsps');
  let release = () => {};
  const held = new Promise<void>((resolve) => (release = resolve));
  await page.route('**/api/session/dsp', async (route) => {
    await held;
    await route.continue();
  });
  await openDsp(page, 'Northline Logistics');
  await expect(page.locator('html')).not.toHaveAttribute('data-app-ready');
  release();
  await atHome(page);
});

test('platform owner looks through a DSP role until they leave the DSP', async ({
  page,
  dispatch,
}) => {
  const owner = await dispatch.client();
  const dsp = owner.session.dsps.find((d: any) => d.name === 'Northline Logistics');
  await owner.select(dsp.id);
  await owner.post('/api/dsp/profile', {
    name: dsp.name,
    abbreviation: 'NLL',
    stationCode: 'DEMO1',
    timezone: 'America/Chicago',
  });
  await owner.select(dsp.id);
  const created = await owner.post('/api/dsp/roles', { name: 'Auditor', permissions: [] });
  expect(created.status).toBe(201);
  await login(page);
  await page.goto(`/#dsp/${dsp.id}/team`);
  const banner = page.getByRole('region', { name: 'DSP viewing mode' });
  const menu = banner.getByLabel('View as role');
  // A platform owner opens a DSP as themselves: its owner's access, and what it hides.
  await expect(banner).toContainText('as Platform Owner');
  await expect(menu).toHaveText('Platform Owner');
  await menu.click();
  await expect(banner.getByRole('button')).toHaveText([
    'Platform Owner',
    'Owner',
    'Manager',
    'Member',
    'Auditor',
    'Exit view',
  ]);
  await banner.getByRole('button', { name: 'Owner', exact: true }).click();
  await expect(banner).toContainText('Viewing Northline Logistics as DSP owner');
  await expect(menu).toHaveText('Owner');
  await menu.click();
  await banner.getByRole('button', { name: 'Auditor', exact: true }).click();
  await expect(banner).toContainText('Viewing Northline Logistics as Auditor');
  await expect(menu).toHaveText('Auditor');
  await expect(page.getByText('This page is not available for your role.')).toBeVisible();
  await expect(page.getByRole('link', { name: 'Timecard', exact: true })).toHaveCount(0);
  await expect(page.getByRole('link', { name: 'Team & Roles', exact: true })).toHaveCount(0);

  await page.reload();
  await expect(banner).toContainText('as Auditor');
  await menu.click();
  await banner.getByRole('button', { name: 'Manager', exact: true }).click();
  await expect(banner).toContainText('as Manager');
  await expect(page.getByRole('link', { name: 'Timecard', exact: true })).toBeVisible();

  await banner.getByRole('button', { name: 'Exit view', exact: true }).click();
  await expect(page.getByRole('heading', { name: 'DSPs', exact: true })).toBeVisible();
  await page.goto(`/#dsp/${dsp.id}/team`);
  await expect(banner).toContainText('as Platform Owner');
  await expect(page.getByRole('link', { name: 'Team & Roles', exact: true })).toBeVisible();
});
test('on a phone, a platform owner changes and leaves a DSP view from the drawer', async ({
  page,
}) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await login(page);
  await openDsp(page, 'Northline Logistics');
  const openNavigation = page.getByRole('button', { name: 'Open navigation' });
  await openNavigation.click();
  // The drawer holds the view's controls in the banner's place: only one of them shows.
  const controls = page.getByRole('region', { name: 'DSP viewing mode' });
  await expect(controls).toContainText('Viewing Northline Logistics');
  await expect(controls).toHaveCount(1);
  await page
    .getByRole('navigation', { name: 'Primary navigation' })
    .getByRole('button', { name: 'Settings', exact: true })
    .click();
  await page.getByRole('link', { name: 'DSP profile', exact: true }).click();
  await page.getByLabel('Name', { exact: true }).fill('Northline Logistics edited');
  // With an edit unsaved, the drawer closes first, so its question can be answered.
  await openNavigation.click();
  const menu = controls.getByLabel('View as role');
  await menu.click();
  await controls.getByRole('button', { name: 'Member', exact: true }).click();
  await page
    .getByRole('dialog', { name: 'Save changes?' })
    .getByRole('button', { name: 'Discard changes', exact: true })
    .click();
  await openNavigation.click();
  await expect(menu).toHaveText('Member');
  await controls.getByRole('button', { name: 'Exit view', exact: true }).click();
  await expect(page.getByRole('heading', { name: 'DSPs', exact: true })).toBeVisible();
});
test('create a DSP and accept its owner invitation while another account is signed in', async ({
  page,
  dispatch,
}) => {
  const errors: string[] = [];
  page.on('pageerror', (error) => errors.push(error.message));
  await login(page);
  await page.getByRole('button', { name: 'Create new DSP', exact: true }).click();
  await page.getByLabel('Owner email').fill('invited-owner@dispatch.test');
  await page.getByRole('dialog').getByRole('button', { name: 'Create DSP', exact: true }).click();
  await expect(
    page.getByText('Invitation email queued for invited-owner@dispatch.test', { exact: true }),
  ).toBeVisible();
  await expect(page.getByLabel('Invitation link')).toHaveCount(0);
  const message = await capturedMail(dispatch.root, 'invited-owner@dispatch.test');
  await page.goto('about:blank');
  await page.setContent(message.html);
  await page.getByRole('link', { name: 'Start DSP onboarding', exact: true }).click();
  await expect(page.getByRole('heading', { name: 'Set up your DSP', exact: true })).toBeVisible();
  await page.getByLabel('DSP name', { exact: true }).fill('Invitation Test DSP');
  await page.getByLabel('Station code', { exact: true }).fill('DEMO1');
  await page.getByRole('button', { name: 'Continue to profile', exact: true }).click();
  await expect(page.getByLabel('Short code', { exact: true })).toBeFocused();
  // A name kept for the platform is taken; the address names the one chosen instead.
  await page.getByLabel('Short code', { exact: true }).fill('TEST');
  await expect(page.getByText('That short code is taken. Choose another.')).toBeVisible();
  await page.getByLabel('Short code', { exact: true }).fill('ITD');
  await expect(
    page.getByText(/Your dashboard will be at itd\.localhost:\d+ · Available/),
  ).toBeVisible();
  await page.getByRole('button', { name: 'Continue to profile', exact: true }).click();
  await expect(
    page.getByRole('heading', { name: 'Create your profile', exact: true }),
  ).toBeFocused();
  await page.getByRole('button', { name: 'Back to DSP setup', exact: true }).click();
  await expect(page.getByLabel('DSP name', { exact: true })).toHaveValue('Invitation Test DSP');
  await page.getByRole('button', { name: 'Continue to profile', exact: true }).click();
  await expect(page.getByLabel('Email address')).toHaveValue('invited-owner@dispatch.test');
  await page.getByLabel('First name', { exact: true }).fill('Invited');
  await page.getByLabel('Last name', { exact: true }).fill('Owner');
  await page.getByLabel('Password', { exact: true }).fill('Invited-secure-1!');
  await page.getByLabel('Confirm password', { exact: true }).fill('Invited-secure-2!');
  await page.getByRole('button', { name: 'Finish setup' }).click();
  await expect(page.getByText('The passwords must match.', { exact: true })).toBeVisible();
  await page.getByLabel('Confirm password', { exact: true }).fill('Invited-secure-1!');
  await page.getByRole('button', { name: 'Finish setup' }).click();
  // The new owner signs in at the DSP's own address.
  await expect(page.getByRole('heading', { name: 'Sign in', exact: true })).toBeVisible();
  expect(new URL(page.url()).hostname).toBe('itd.localhost');
  await page.getByLabel('Email address').fill('invited-owner@dispatch.test');
  await page.getByLabel('Password', { exact: true }).fill('Invited-secure-1!');
  await page.getByRole('button', { name: 'Sign in', exact: true }).click();
  expect(errors).toEqual([]);
  await atHome(page);
});

test('account settings name the account and refuse mismatched new passwords', async ({ page }) => {
  await login(page);
  await page.getByRole('link', { name: 'Settings', exact: true }).click();
  await expect(page.getByRole('tab', { name: 'Profile', exact: true })).toBeVisible();
  const badge = page.locator('.profile-badge');
  await expect(badge.getByRole('heading', { name: 'Platform Owner' })).toBeVisible();
  await expect(badge).toContainText(demo.email);
  await page.getByRole('tab', { name: 'Security', exact: true }).click();
  await page.getByRole('button', { name: 'Change password', exact: true }).click();
  await page.getByLabel('Current password', { exact: true }).fill(demo.password);
  await page.getByLabel('New password', { exact: true }).fill('Different-password-1!');
  await page.getByLabel('Confirm password', { exact: true }).fill('Different-password-2!');
  await page.getByRole('button', { name: 'Save password', exact: true }).click();
  await expect(page.getByRole('alert')).toHaveText('The new passwords must match.');
});

test('Timecard opens while its view loads, and its collections are scheduled on Collectors', async ({
  page,
}) => {
  await login(page);
  await page.getByRole('button', { name: /Northline Logistics/ }).click();
  let releaseView!: () => void;
  let viewRequested!: () => void;
  const viewPending = new Promise<void>((resolve) => (releaseView = resolve));
  const requested = new Promise<void>((resolve) => (viewRequested = resolve));
  await page.route('**/api/session/dsp', async (route) => {
    viewRequested();
    await viewPending;
    await route.continue();
  });
  try {
    await page
      .getByRole('region', { name: 'Northline Logistics', exact: true })
      .getByRole('button', { name: 'View', exact: true })
      .click();
    await requested;
    const dspId = new URL(page.url()).hash.split('/')[1]!;
    const paycom = page.getByRole('link', { name: 'Timecard', exact: true });
    await expect(paycom).toHaveAttribute('href', `#dsp/${dspId}/paycom`);
    await expect(
      page
        .getByRole('navigation', { name: 'Primary navigation' })
        .getByRole('button', { name: 'Settings', exact: true }),
    ).toBeVisible();
    await paycom.click();
    expect(new URL(page.url()).hash).toBe(`#dsp/${dspId}/paycom`);
  } finally {
    releaseView();
  }
  await expect(page.getByRole('tab', { name: 'Collections', exact: true })).toHaveCount(0);
  await page.getByRole('main').getByRole('button', { name: 'Settings', exact: true }).click();
  await expect(page).toHaveURL(/\/settings\?tab=timecard$/);
  await page
    .getByRole('navigation', { name: 'Settings', exact: true })
    .getByRole('link', { name: 'Collectors', exact: true })
    .click();
  const collections = page.getByRole('navigation', { name: 'Collections' });
  const timecards = page.getByRole('region', { name: 'Timecards', exact: true });
  const save = (region: typeof timecards) =>
    region.getByRole('button', { name: 'Save', exact: true }).click();
  await collections.getByRole('button', { name: /^Timecards/ }).click();
  await timecards.getByRole('button', { name: 'Add rule' }).click();
  await timecards.getByRole('radio', { name: 'Repeat during hours' }).click();
  await timecards.getByLabel('Every', { exact: true }).selectOption({ label: '2 hr' });
  await timecards.getByLabel('From', { exact: true }).fill('06:00');
  await timecards.getByLabel('To', { exact: true }).fill('18:00');
  await save(timecards);
  const listed = collections.getByRole('button', { name: /^Timecards/ });
  await expect(listed).toContainText('Every day, every 2 hr, 6:00 AM to 6:00 PM');
  await page.reload();
  await expect(listed).toContainText('Every day, every 2 hr, 6:00 AM to 6:00 PM');
  await timecards.getByRole('button', { name: 'Edit', exact: true }).click();
  await timecards.getByRole('radio', { name: 'Once a day' }).click();
  await timecards.getByLabel('Time 1').fill('21:00');
  await save(timecards);
  await expect(listed).toContainText('Every day at 9:00 PM');
  const on = timecards.getByRole('switch', { name: 'On schedule' });
  // It turns at once, and the schedule stays as it was while it saves.
  const turning = '**/enabled';
  let release = () => {};
  const held = new Promise<void>((resolve) => (release = resolve));
  await page.route(turning, async (route) => {
    await held;
    await route.continue();
  });
  await on.click();
  await expect(on).not.toBeChecked();
  await expect(on).toBeEnabled();
  await expect(timecards.getByRole('button', { name: 'Add rule' })).toBeEnabled();
  const answered = page.waitForResponse((response) => response.url().endsWith('/enabled'));
  release();
  await answered;
  await page.unroute(turning);
  await expect(on).not.toBeChecked();
  await page.reload();
  await expect(on).not.toBeChecked();
  await timecards.getByRole('button', { name: 'Delete rule' }).click();
  await save(timecards);
  await expect(listed).toContainText('Not scheduled');
  // Meal breaks come from Cortex, not connected yet: their rule saves, off till it is.
  const meals = page.getByRole('region', { name: 'Meal breaks', exact: true });
  await collections.getByRole('button', { name: /^Meal breaks/ }).click();
  await meals.getByRole('button', { name: 'Add rule' }).click();
  await meals.getByLabel('Time 1').fill('16:00');
  await save(meals);
  await expect(meals.getByRole('switch', { name: 'On schedule' })).not.toBeChecked();
  await page.setViewportSize({ width: 390, height: 844 });
  await expect(meals).toBeVisible();
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
});

test('archived Diagnostics creates a synthetic DSP and excludes Plugins and Backups navigation', async ({
  page,
}) => {
  await login(page);
  await atPage(page, 'platform:dsps');
  await expect(page.getByRole('link', { name: /Plugins|Backups/ })).toHaveCount(0);
  await page.getByRole('link', { name: 'Diagnostics', exact: true }).click();
  await expect(page.getByRole('region', { name: 'Browsers', exact: true })).toContainText(
    'per browser',
  );
  await page.getByRole('tab', { name: 'Test DSPs', exact: true }).click();
  await page.getByRole('button', { name: 'Deploy test DSP', exact: true }).click();
  await expect(
    page.getByText('Synthetic data prepared · Available', { exact: true }),
  ).toBeVisible();
  await page.getByRole('link', { name: 'Manage test DSPs in DSPs', exact: true }).click();
  await expect(page.getByRole('button', { name: /Test DSP 20/ })).toBeVisible();
});
