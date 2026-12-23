import type { Page } from '@playwright/test';
import type { HubToday } from '../../api/generated/HubToday.js';
import {
  test as base,
  demo,
  type Dispatch,
  expect,
  expectEverySize,
  login,
  openDsp,
  placeWidgets,
} from '../../../../core/shell/tests/support/fixtures.js';
import { hubEnv, letsPlay, standIn } from '../support/hub.js';

// A server with a hub, which is a small stand-in for its page that speaks the contract.
const test = base.extend<{ hub: Awaited<ReturnType<typeof standIn>> }>({
  hub: async ({}, use) => {
    const hub = await standIn();
    try {
      await use(hub);
    } finally {
      await hub.close();
    }
  },
  dispatchOptions: async ({ hub }, use) => use({ env: hubEnv(hub.origin) }),
});

const shown = (page: Page) => page.frameLocator('iframe[title="Games"]');
const heading = (page: Page) => shown(page).getByRole('heading', { level: 1 });
const press = (page: Page, name: string) => shown(page).getByRole('button', { name }).click();
/** Signs in as a member who may play. */
async function asPlayer(page: Page, dispatch: Dispatch) {
  const owner = await dispatch.client();
  const dsp = owner.session.dsps.find((d: { name: string }) => d.name === 'Northline Logistics');
  await letsPlay(owner, dsp.id);
  await login(page, demo.member);
}

test('the Games page is the hub, which refreshing, Back and links keep where it is', async ({
  page,
  dispatch,
  hub,
}) => {
  await asPlayer(page, dispatch);
  await page.getByRole('link', { name: 'Games', exact: true }).click();
  await expect(heading(page)).toHaveText('/');
  await expect(page.getByRole('heading', { name: 'Daily' })).toHaveCount(0);
  await expect(page).toHaveURL(/\bgames$/);

  // It fills the page to the window's edges, beside the sidebar.
  const frame = (await page.locator('iframe[title="Games"]').boundingBox())!;
  const sidebar = (await page.locator('.desktop-sidebar').boundingBox())!;
  const window = page.viewportSize()!;
  expect([frame.x, frame.x + frame.width, frame.y + frame.height]).toEqual([
    sidebar.x + sidebar.width,
    window.width,
    window.height,
  ]);

  // The hub is asked for a ticket's sake only when it says it needs one.
  await expect(shown(page).locator('#who')).toContainText('member');
  await expect(shown(page).locator('#tickets')).toBeEmpty();
  await press(page, 'Sign in');
  await expect(shown(page).locator('#tickets')).toHaveText('member;');

  await press(page, 'Leaderboards');
  await expect(page).toHaveURL(/\bgames\?at=%2Fboards$/);
  await press(page, 'Wordy');
  await expect(page).toHaveURL(/\bgames\?at=%2Fwordy$/);
  await expect(page.locator('iframe[title="Games"]')).toBeFocused();
  await page.goBack();
  await expect(heading(page)).toHaveText('/boards');
  await expect(page).toHaveURL(/\bgames\?at=%2Fboards$/);

  // The sidebar's link goes to the hub's first page, and Back to where it was.
  await page.getByRole('link', { name: 'Games', exact: true }).click();
  await expect(heading(page)).toHaveText('/');
  await expect(page).toHaveURL(/\bgames$/);
  await page.goBack();
  await expect(heading(page)).toHaveText('/boards');
  // All of it in the one page the hub opened with.
  expect(hub.opened).toEqual(['/']);

  // Opened again where it was, by refreshing and by leaving, each step from before is still one.
  await page.reload();
  await expect(heading(page)).toHaveText('/boards');
  await page.getByRole('link', { name: 'Home Page', exact: true }).click();
  await expect(page.locator('iframe[title="Games"]')).toHaveCount(0);
  await page.goBack();
  await expect(heading(page)).toHaveText('/boards');
  await expect(page).toHaveURL(/\bgames\?at=%2Fboards$/);
  await page.goBack();
  await expect(heading(page)).toHaveText('/');
  await page.goForward();
  await expect(heading(page)).toHaveText('/boards');
  expect(hub.opened).toEqual(['/', '/boards', '/boards']);
});

test("the hub's own way back is the browser's, where that leads there", async ({
  page,
  dispatch,
}) => {
  await asPlayer(page, dispatch);
  await page.getByRole('link', { name: 'Games', exact: true }).click();
  await press(page, 'Wordy');
  await expect(page).toHaveURL(/\bgames\?at=%2Fwordy$/);
  await press(page, 'Back');
  await expect(page).toHaveURL(/\bgames$/);
  await expect(heading(page)).toHaveText('/');
  // Gone back to, the game is ahead.
  await page.goForward();
  await expect(heading(page)).toHaveText('/wordy');
  await press(page, 'Leaderboards');
  await press(page, 'Back');
  // Reached from the game, the first page takes the leaderboards' place.
  await expect(page).toHaveURL(/\bgames$/);
  await page.goBack();
  await expect(heading(page)).toHaveText('/wordy');
});

test("the hub is in the dashboard's light or dark, and changes with it", async ({ page }) => {
  await page.emulateMedia({ colorScheme: 'dark' });
  await login(page);
  await openDsp(page, 'Northline Logistics');
  await page.getByRole('link', { name: 'Games', exact: true }).click();
  await expect(shown(page).locator('html')).toHaveAttribute('data-theme', 'dark');
  await page.emulateMedia({ colorScheme: 'light' });
  await expect(shown(page).locator('html')).toHaveAttribute('data-theme', 'light');
});

test("on a phone the dashboard's bar stays but while a game is open", async ({
  page,
  dispatch,
}) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await asPlayer(page, dispatch);
  await page.getByRole('button', { name: 'Open navigation' }).click();
  await page.getByRole('link', { name: 'Games', exact: true }).click();
  const bar = page.locator('.topbar');
  await expect(heading(page)).toHaveText('/');
  await expect(bar).toBeVisible();
  await press(page, 'Wordy');
  await expect(bar).toBeHidden();
  expect((await page.locator('iframe[title="Games"]').boundingBox())!).toEqual({
    x: 0,
    y: 0,
    width: 390,
    height: 844,
  });
  await press(page, 'Home');
  await expect(bar).toBeVisible();
});

test("the platform owner's own sidebar has the hub's administration", async ({ page }) => {
  await login(page);
  await page.getByRole('link', { name: 'Games', exact: true }).click();
  await expect(shown(page).locator('#who')).toHaveText('null');
  await press(page, 'Sign in');
  await expect(shown(page).locator('#tickets')).toHaveText('admin;');
  await press(page, 'Leaderboards');
  await expect(page).toHaveURL(/#games\?at=%2Fboards$/);
  // Which is what Games opens on.
  await page.getByRole('link', { name: 'Games', exact: true }).click();
  await expect(heading(page)).toHaveText('/admin');
  await expect(page).toHaveURL(/#games$/);
});

test("the Home widget shows the member's day and their DSP's place, and opens the Games page", async ({
  page,
  dispatch,
}) => {
  const owner = await dispatch.client();
  const dsp = owner.session.dsps.find((d: { name: string }) => d.name === 'Northline Logistics');
  await placeWidgets(owner, dsp.id, [{ id: 'games.today', columns: 3, rows: 2 }]);
  await login(page);
  await openDsp(page, dsp.name);
  const widget = page.getByRole('article', { name: 'Games' });
  await expect(widget.getByRole('img')).toHaveCount(6);
  await expect(widget.locator('[data-done="true"]')).toHaveCount(2);
  await expect(widget.locator('footer')).toHaveText('NLL today3rd of 12');
  await widget.getByRole('link').click();
  await expect(heading(page)).toHaveText('/admin');
  await expectEverySize(page, dsp.id, 'games.today', (grid) =>
    expect(grid.locator('.widget:not(:has(.widget-count, .games-today-rings))')).toHaveCount(0),
  );
});

test('a hub that answers nothing leaves the widget its header alone', async ({
  page,
  dispatch,
}) => {
  const owner = await dispatch.client();
  const dsp = owner.session.dsps.find((d: { name: string }) => d.name === 'Northline Logistics');
  await placeWidgets(owner, dsp.id, [{ id: 'games.today', columns: 3, rows: 2 }]);
  await page.route('**/api/dsp/games/today', (route) =>
    route.fulfill({ json: { games: [], rank: null, of: 0 } satisfies HubToday }),
  );
  await login(page);
  const answered = page.waitForResponse('**/api/dsp/games/today');
  await openDsp(page, dsp.name);
  await answered;
  await expect(page.getByRole('article', { name: 'Games' })).toHaveText('Games');
});
