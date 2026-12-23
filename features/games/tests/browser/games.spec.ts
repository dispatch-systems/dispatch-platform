import type { Categories } from '../../api/generated/Categories.js';
import type { GameLeaderboard } from '../../api/generated/GameLeaderboard.js';
import type { GamesLibrary } from '../../api/generated/GamesLibrary.js';
import type { Vault } from '../../api/generated/Vault.js';
import type { Wordy } from '../../api/generated/Wordy.js';
import type { Locator, Page } from '@playwright/test';
import { test, expect, login, openDsp } from '../../../../core/shell/tests/support/fixtures.js';

// The seeded DSP has every feature switched on, and its owner holds every permission.

/** Holds the answer to the first read of `url` back until it is let go, as it was when asked. */
function held(page: Page, url: string) {
  let release!: () => void;
  const released = new Promise<void>((resolve) => {
    release = resolve;
  });
  const asked = new Promise<void>((resolve) => {
    void page.route(
      url,
      async (route) => {
        const response = await route.fetch();
        resolve();
        await released;
        await route.fulfill({ response });
      },
      { times: 1 },
    );
  });
  return { asked, release };
}

/**
 * Holds the answer to whether a game is new to the member: `asked` once the page has asked,
 * and `answer` lets it through and waits for the library the page then reads again.
 */
function heldIntroduction(page: Page) {
  let through!: () => Promise<void>;
  const asked = new Promise<void>((held) => {
    void page.route('**/api/dsp/games/introduced', (route) => {
      through = () => route.continue();
      held();
    });
  });
  const answer = async () => {
    const taken = page.waitForResponse(
      (read) => read.url().endsWith('/api/dsp/games') && read.request().method() === 'GET',
    );
    await through();
    await taken;
  };
  return { asked, answer };
}

test('a member opens a game from the library, is shown how to play it once, and plays it from the keyboard', async ({
  page,
}) => {
  await login(page);
  await openDsp(page, 'Northline Logistics');
  await page.getByRole('link', { name: 'Games', exact: true }).click();
  await expect(page.getByRole('heading', { name: 'Daily', level: 1 })).toBeVisible();
  await page.getByRole('button', { name: 'Wordy Play' }).click();

  // Their first time in a game, it says how it is played by itself.
  const guide = page.getByRole('dialog', { name: 'How to play' });
  await expect(guide.getByText('Guess the word in six tries.')).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(guide).toBeHidden();

  // The game is a page of its own in a frame, which has the keyboard once it has drawn.
  const game = page.frameLocator('iframe[title="Wordy"]');
  await expect(game.getByRole('button', { name: 'Enter' })).toBeVisible();
  await expect(page.locator('iframe[title="Wordy"]')).toBeFocused();
  // A legal guess outside the answer pool leaves a second turn for the focus check.
  await page.keyboard.type('abler');
  await page.keyboard.press('Enter');
  // The server marks the guess: each letter in its place, elsewhere, or not in the word.
  const marked = /^[abler], (in the right place|in the word, elsewhere|not in the word)$/;
  const tiles = game.getByRole('img', { name: marked });
  await expect(tiles).toHaveCount(5);
  // Finish the row and freeze any new symbol animations to catch a replay of the reveal.
  await tiles.evaluateAll((cells) => {
    for (const cell of cells) for (const animation of cell.getAnimations()) animation.finish();
    document.styleSheets[0]!.insertRule(
      'main [role="img"] svg { animation-play-state: paused !important }',
    );
  });
  const contrast = page.getByRole('button', { name: 'High contrast' });
  await contrast.click();
  await expect(tiles.last().locator('svg')).toHaveCSS('opacity', '1');
  await page.keyboard.type('z');
  await expect(game.getByRole('img', { name: 'z', exact: true })).toBeVisible();
  await page.keyboard.press('Backspace');
  await expect(tiles.locator('svg')).toHaveCount(5);

  // The library has the guess as they come back to it: their day is begun, and goes on.
  await page.getByRole('button', { name: 'Games' }).click();
  await expect(page.getByRole('heading', { name: 'Daily', level: 1 })).toBeVisible();
  await expect(page.getByRole('button', { name: 'Wordy Continue' })).toBeVisible();

  // Only that once: opened again, on a page loaded anew, it waits to be asked.
  await page.reload();
  await page.getByRole('button', { name: 'Wordy' }).click();
  await expect(page.locator('iframe[title="Wordy"]')).toBeFocused();
  await expect(guide).toBeHidden();
  await expect(game.getByRole('img', { name: marked })).toHaveCount(5);
  await page.getByRole('button', { name: 'How to play' }).click();
  await expect(guide).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(guide).toBeHidden();

  await expect(contrast).toHaveAttribute('aria-pressed', 'true');
  // A direct link to a different game keeps the library mounted.
  await page.evaluate(() => {
    location.hash = location.hash.replace('game=wordy', 'game=huey');
  });
  await expect(page.locator('iframe[title="Huey"]')).toBeVisible();
  await expect(guide).toBeVisible();
});

test('a game that is not daily is listed apart, and opens with no leaderboard', async ({
  page,
}) => {
  // There is none yet, so Huey stands in for one.
  await page.route('**/api/dsp/games', (route) =>
    route.fulfill({
      json: {
        games: [
          { id: 'wordy', name: 'Wordy', introduced: true, progress: 0 },
          { id: 'huey', name: 'Huey', introduced: true, progress: null },
        ],
      } satisfies GamesLibrary,
    }),
  );
  await login(page);
  await openDsp(page, 'Northline Logistics');
  await page.getByRole('link', { name: 'Games', exact: true }).click();
  await expect(page.getByRole('button', { name: 'Wordy Play' })).toBeVisible();
  await expect(page.getByRole('heading', { name: 'Games', level: 2 })).toBeVisible();
  await page.getByRole('button', { name: 'Huey', exact: true }).click();
  await expect(page.locator('iframe[title="Huey"]')).toBeVisible();
  await expect(page.getByRole('button', { name: 'How to play' })).toBeVisible();
  await expect(page.getByRole('button', { name: 'Leaderboard' })).toHaveCount(0);
});

test('how to play, read before the game finds the member new to it, does not open again', async ({
  page,
}) => {
  await login(page);
  await openDsp(page, 'Summit Delivery');
  await page.getByRole('link', { name: 'Games', exact: true }).click();
  // Whether this is their first time is still on its way as they ask for it themselves.
  const { asked, answer } = heldIntroduction(page);
  await page.getByRole('button', { name: 'Wordy' }).click();
  await asked;
  const guide = page.getByRole('dialog', { name: 'How to play' });
  await page.getByRole('button', { name: 'How to play' }).click();
  await expect(guide).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(guide).toBeHidden();

  // The answer comes, and the library is read again once the page has taken it.
  await answer();
  await expect(guide).toBeHidden();
});

test('how to play, come by itself while the leaderboard is open, waits for it to close', async ({
  page,
}) => {
  await login(page);
  await openDsp(page, 'Summit Delivery');
  await page.getByRole('link', { name: 'Games', exact: true }).click();
  const { asked, answer } = heldIntroduction(page);
  await page.getByRole('button', { name: 'Wordy' }).click();
  await asked;
  await page.getByRole('button', { name: 'Leaderboard' }).click();
  const board = page.getByRole('dialog', { name: 'Leaderboard' });
  await expect(board).toBeVisible();

  // It is their first time, the answer says: one dialog has the keyboard, the one they opened.
  await answer();
  const guide = page.getByRole('dialog', { name: 'How to play' });
  await expect(guide).toBeHidden();
  await page.keyboard.press('Escape');
  await expect(board).toBeHidden();
  await expect(guide).toBeVisible();
});

test("a member opens Wordy's leaderboard from the game, and picks its days and players", async ({
  page,
}) => {
  await login(page);
  await openDsp(page, 'Northline Logistics');
  await page.getByRole('link', { name: 'Games', exact: true }).click();
  await page.getByRole('button', { name: 'Wordy' }).click();
  const guide = page.getByRole('dialog', { name: 'How to play' });
  await expect(guide).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(guide).toBeHidden();

  await page.getByRole('button', { name: 'Leaderboard' }).click();
  const board = page.getByRole('dialog', { name: 'Leaderboard' });
  await expect(board.getByText('Best streak')).toBeVisible();
  for (const chosen of ['Today', 'My DSP'])
    await expect(board.getByRole('button', { name: chosen })).toHaveAttribute(
      'aria-pressed',
      'true',
    );

  // Their own DSP's players at first: the four made-up ones a seeded DSP with demo data has.
  await board.getByRole('button', { name: 'All time' }).click();
  const players = board.getByRole('listitem');
  await expect(players).toHaveCount(4);
  await expect(players.filter({ hasText: 'nll' })).toHaveCount(4);
  // Then every DSP's.
  await board.getByRole('button', { name: 'All DSPs' }).click();
  await expect(board.getByRole('button', { name: 'All DSPs' })).toHaveAttribute(
    'aria-pressed',
    'true',
  );
  await expect(players).toHaveCount(8);

  // They stay while another choice's are read.
  const month = held(page, '**/wordy/leaderboard?period=month*');
  await board.getByRole('button', { name: 'This month' }).click();
  await month.asked;
  await expect(players).toHaveCount(8);
  month.release();
  await expect(board.locator('.games-players')).toHaveAttribute('aria-busy', 'false');

  // Offline, a choice shows nothing of the one before it, but its own players once read.
  await page.context().setOffline(true);
  await board.getByRole('button', { name: 'My DSP' }).click();
  await expect(board.getByRole('status')).toContainText('offline');
  await expect(players).toHaveCount(0);
  await board.getByRole('button', { name: 'All time' }).click();
  await expect(players).toHaveCount(4);
  await page.context().setOffline(false);

  // Closed, the game has the keyboard again.
  await page.keyboard.press('Escape');
  await expect(board).toBeHidden();
  await expect(page.locator('iframe[title="Wordy"]')).toBeFocused();
});

test('a cancelled Huey drag lets go, and a finished palette survives reopening the game', async ({
  page,
}) => {
  await login(page);
  await openDsp(page, 'Northline Logistics');
  await page.getByRole('link', { name: 'Games', exact: true }).click();
  await page.getByRole('button', { name: 'Huey' }).click();
  const guide = page.getByRole('dialog', { name: 'How to play' });
  await expect(guide).toBeVisible();
  await page.keyboard.press('Escape');
  const game = page.frameLocator('iframe[title="Huey"]');
  const wheel = game.getByRole('group', { name: 'Color wheel' });
  await expect(wheel).toBeVisible();
  const box = (await wheel.boundingBox())!;
  const output = game.getByRole('textbox', { name: 'Hex color' });
  await expect(output).toHaveValue('#FFFFFF');
  await expect(game.getByRole('slider', { name: 'Brightness' })).toHaveValue('100');
  const prior = await output.inputValue();
  await page.mouse.move(box.x + box.width / 3, box.y + box.height / 2);
  await page.mouse.down();
  await expect(output).not.toHaveValue(prior);
  const held = await output.inputValue();
  await wheel.dispatchEvent('pointercancel', { pointerId: 1, pointerType: 'mouse' });
  await page.mouse.move(box.x + box.width / 2, box.y + box.height * 0.8);
  await page.mouse.up();
  await expect(output).toHaveValue(held);
  await game.getByRole('slider', { name: 'Brightness' }).press('Home');
  await expect(output).toHaveValue('#000000');
  const reveal = game.getByRole('button', { name: 'Reveal' });
  await output.fill('#12a');
  await expect(reveal).toBeDisabled();
  await output.fill('12aaff');
  await output.press('Enter');
  await expect(output).toHaveValue('#12AAFF');
  await expect(game.locator('.paint')).toHaveCSS('background-color', 'rgb(18, 170, 255)');
  // First request never arrives, second commits but its response is lost.
  let posts = 0;
  await page.route(
    '**/huey/guess',
    async (route) => {
      if (++posts === 2) expect((await route.fetch()).ok()).toBe(true);
      await route.abort();
    },
    { times: 2 },
  );
  await reveal.click();
  await expect(game.getByRole('alert')).toBeVisible();
  await expect(output).toHaveValue('#12AAFF');
  const comparisons: string[][] = [];
  for (let i = 0; i < 5; i++) {
    if (i) await expect(output).toHaveValue('#FFFFFF');
    const chosen = await output.inputValue();
    await reveal.click();
    await expect(game.locator('.pair code').first()).toHaveText(chosen);
    await expect(game.getByText('Target', { exact: true })).toBeVisible();
    comparisons.push(await game.locator('.pair code').allTextContents());
    const report = game.getByRole('button', { name: 'Report color' });
    await expect(report).toBeEnabled();
    if (i === 0 || i === 4) {
      await report.click();
      await expect(game.getByRole('button', { name: 'Reported' })).toBeDisabled();
    }
    await game.getByRole('button', { name: i === 4 ? 'View results' : 'Next color' }).click();
  }
  await expect(game.getByRole('img')).toHaveCount(10);
  for (const [i, colors] of comparisons.entries()) {
    const row = game.getByRole('button', { name: new RegExp('^Round ' + (i + 1) + ',') });
    await row.click();
    await expect(row.locator('code')).toHaveText(colors);
    const guess = await row.getByRole('img', { name: 'Your guess ' + colors[0] }).boundingBox();
    const answer = await row.getByRole('img', { name: 'Answer ' + colors[1] }).boundingBox();
    expect(guess!.y).toBe(answer!.y);
    expect(guess!.x + guess!.width).toBeCloseTo(answer!.x, 1);
  }
  await game.getByRole('button', { name: /^Round 2,/ }).click();
  await game.getByRole('button', { name: 'Report color' }).click();
  await expect(game.getByRole('button', { name: 'Reported' })).toBeDisabled();
  await game.getByRole('button', { name: 'Share result' }).click();
  const share = page.getByRole('dialog', { name: 'Share result' });
  await expect(share.getByRole('img')).toHaveAccessibleName(
    /^🎨 Huey #\d+ · \d+\/500 \d+ · \d+ · \d+ · \d+ · \d+ 🏆 Best \d+ · 🔥 1 day$/,
  );
  const download = page.waitForEvent('download');
  await share.getByRole('button', { name: 'Save image' }).click();
  expect((await download).suggestedFilename()).toMatch(/^Huey-\d+\.png$/);
  await page.reload();
  await expect(game.getByRole('img')).toHaveCount(10);
  await game.getByRole('button', { name: /^Round 2,/ }).click();
  await expect(game.getByRole('button', { name: 'Reported' })).toBeDisabled();
  await game.getByRole('button', { name: 'Leaderboard', exact: true }).click();
  await expect(page.getByRole('dialog', { name: 'Leaderboard' })).toBeVisible();
});

async function openWordy(page: Page) {
  await login(page);
  await openDsp(page, 'Northline Logistics');
  await page.getByRole('link', { name: 'Games', exact: true }).click();
  await page.getByRole('button', { name: 'Wordy' }).click();
  const guide = page.getByRole('dialog', { name: 'How to play' });
  await expect(guide).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(guide).toBeHidden();
  return page.frameLocator('iframe[title="Wordy"]');
}

test('Wordy retries an unreadable board and recovers a saved guess whose reply was lost', async ({
  page,
}) => {
  await page.route('**/wordy/today', (route) =>
    route.fulfill({ contentType: 'text/html', body: '<html></html>' }),
  );
  const game = await openWordy(page);
  await expect(game.getByRole('button', { name: 'Retry loading' })).toBeVisible();
  await page.unroute('**/wordy/today');
  await game.getByRole('button', { name: 'Retry loading' }).click();
  let writes = 0;
  await page.route('**/wordy/guess', async (route) => {
    writes++;
    const response = await route.fetch();
    expect(response.ok()).toBe(true);
    await route.abort();
  });
  // A guess outside the answer pool, so the day goes on.
  await game.getByRole('button', { name: 'a', exact: true }).click();
  await page.keyboard.press('Enter');
  await expect(game.getByRole('img', { name: 'a', exact: true })).toHaveCount(1);
  for (const name of 'bler') await game.getByRole('button', { name, exact: true }).click();
  await game.getByRole('button', { name: 'Enter' }).click();
  await expect(game.getByRole('img', { name: /^[abler], / })).toHaveCount(5);
  expect(writes).toBe(1);
  // The library has it too, though nothing told it the guess was kept.
  await page.getByRole('button', { name: 'Games' }).click();
  await expect(page.getByRole('button', { name: 'Wordy Continue' })).toBeVisible();
});

test('a finished Wordy board reopens at Pacific midnight after the daylight saving change', async ({
  page,
}) => {
  await page.clock.install({ time: new Date('2030-03-11T06:59:00Z') });
  let next = false;
  await page.route('**/wordy/today', (route) =>
    route.fulfill({
      json: next
        ? ({
            day: '2030-03-11',
            number: 129,
            resetsAt: Date.parse('2030-03-12T07:00:00Z'),
            result: null,
            limit: 6,
            guesses: [],
            outcome: 'playing',
            answer: null,
          } satisfies Wordy)
        : ({
            day: '2030-03-10',
            limit: 6,
            guesses: [{ word: 'crane', marks: ['right', 'right', 'right', 'right', 'right'] }],
            outcome: 'solved',
            number: 128,
            resetsAt: Date.parse('2030-03-11T07:00:00Z'),
            result: { points: 6, rank: 1, streak: 8 },
            answer: 'crane',
          } satisfies Wordy),
    }),
  );
  const game = await openWordy(page);
  await expect(game.getByText('Solved')).toBeVisible();
  await expect(page.getByRole('heading', { name: 'Wordy #128' })).toBeVisible();
  await expect(game.getByText('Solved in 1/6')).toBeVisible();
  await expect(game.getByText('+6')).toBeVisible();
  await expect(game.getByText('8 days')).toBeVisible();
  await expect(game.getByRole('button', { name: "#1, today's DSP leaderboard" })).toBeVisible();
  await expect(game.getByText(/Next Wordy/)).toContainText(/00:00:\d\d/);
  await game.getByRole('button', { name: 'Share result' }).click();
  const sharing = page.getByRole('dialog', { name: 'Share result' });
  await expect(sharing.locator('pre')).toHaveText('Wordy #128 · 1/6 🟩🟩🟩🟩🟩 🔥 8-day streak');
  // A fast device hits midnight before the server. Its first read still says solved.
  const early = page.waitForResponse('**/wordy/today');
  await page.clock.fastForward(60_000);
  await early;
  await expect(game.getByText('Solved')).toBeVisible();
  next = true;
  await page.clock.fastForward(20_000);
  await expect(sharing).toBeHidden();
  await expect(page.getByRole('heading', { name: 'Wordy #129' })).toBeVisible();
  await expect(game.getByRole('button', { name: 'Enter' })).toBeEnabled();
  await expect(game.getByRole('img', { name: 'empty' })).toHaveCount(30);
});

test("Today's players read just before midnight are not shown as the next day's", async ({
  page,
}) => {
  await page.clock.install({ time: new Date('2030-03-11T06:59:50Z') });
  let players = ['Yesterday P.'];
  await page.route('**/wordy/leaderboard?*', (route) =>
    route.fulfill({
      json: {
        mine: { streak: 0, bestStreak: 0, played: 0, points: 0 },
        rows: players.map((name) => ({ you: false, rank: 1, name, dsp: '', points: 6, streak: 1 })),
      } satisfies GameLeaderboard,
    }),
  );
  await openWordy(page);
  await page.getByRole('button', { name: 'Leaderboard' }).click();
  const board = page.getByRole('dialog', { name: 'Leaderboard' });
  await expect(board.getByText('Yesterday P.')).toBeVisible();
  await board.getByRole('button', { name: 'All time' }).click();
  await expect(board.locator('.games-players')).toHaveAttribute('aria-busy', 'false');
  players = [];
  await page.clock.fastForward(15_000);
  await board.getByRole('button', { name: 'Today' }).click();
  await expect(board.getByText('No games yet')).toBeVisible();
  await expect(board.getByText('Yesterday P.')).toHaveCount(0);
});

/** Opens Wordy, holding its own page back until it is let go, and waits for `asked` meanwhile. */
async function openWordyLate<T>(page: Page, asked: () => Promise<T>) {
  let release!: () => void;
  const released = new Promise<void>((resolve) => {
    release = resolve;
  });
  await page.route('**/games/frames/wordy', async (route) => {
    await released;
    await route.continue();
  });
  const early = asked();
  const game = await openWordy(page);
  await early;
  return { game, release };
}

test('a game whose page comes after Pacific midnight opens on the new day', async ({ page }) => {
  await page.clock.install({ time: new Date('2030-03-11T06:59:00Z') });
  let next = false;
  await page.route('**/wordy/today', (route) =>
    route.fulfill({
      json: {
        day: next ? '2030-03-11' : '2030-03-10',
        number: next ? 129 : 128,
        resetsAt: Date.parse(next ? '2030-03-12T07:00:00Z' : '2030-03-11T07:00:00Z'),
        result: null,
        limit: 6,
        guesses: [],
        outcome: 'playing',
        answer: null,
      } satisfies Wordy,
    }),
  );
  const { release } = await openWordyLate(page, () => page.waitForResponse('**/wordy/today'));
  next = true;
  await page.clock.fastForward(60_000);
  release();
  await expect(page.getByRole('heading', { name: /^Wordy #/ })).toHaveText('Wordy #129');
});

test('a game asks again for a day that could not be read before its page came', async ({
  page,
}) => {
  await page.route('**/wordy/today', (route) => route.abort(), { times: 1 });
  const { game, release } = await openWordyLate(page, () =>
    page.waitForEvent('requestfailed', (request) => request.url().endsWith('/wordy/today')),
  );
  release();
  await expect(game.getByRole('img', { name: 'empty' })).toHaveCount(30);
});

test('an open leaderboard picks up a guess that was still on its way', async ({ page }) => {
  const game = await openWordy(page);
  let hold!: () => void;
  let release!: () => void;
  const held = new Promise<void>((resolve) => {
    hold = resolve;
  });
  const released = new Promise<void>((resolve) => {
    release = resolve;
  });
  await page.route('**/wordy/guess', async (route) => {
    hold();
    await released;
    await route.continue();
  });
  for (const name of 'crane') await game.getByRole('button', { name, exact: true }).click();
  await game.getByRole('button', { name: 'Enter' }).click();
  await held;
  await page.getByRole('button', { name: 'Leaderboard' }).click();
  const played = page
    .getByRole('dialog')
    .getByText('Played', { exact: true })
    .locator('..')
    .locator('dd');
  await expect(played).toHaveText('0');
  release();
  await expect(played).toHaveText('1');
});

test('reconnecting keeps a draft until a competing board advances the same turn', async ({
  page,
}) => {
  const game = await openWordy(page);
  const enter = game.getByRole('button', { name: 'Enter' });
  await expect(enter).toBeEnabled();
  await page.context().setOffline(true);
  for (const name of 'slate') await game.getByRole('button', { name, exact: true }).click();
  await enter.click();
  await expect(game.getByRole('button', { name: 'Retry loading' })).toBeVisible();
  await page.context().setOffline(false);
  await expect(game.getByRole('button', { name: 'Retry loading' })).toBeHidden();
  await expect(game.getByRole('img', { name: /^[slate]$/ })).toHaveCount(5);
  const second = await page.context().newPage();
  await second.goto(page.url());
  const other = second.frameLocator('iframe[title="Wordy"]');
  for (const name of 'abaft') await other.getByRole('button', { name, exact: true }).click();
  await other.getByRole('button', { name: 'Enter' }).click();
  await expect(other.getByRole('img', { name: /^[abaft], / })).toHaveCount(5);
  await second.close();
  await enter.click();
  await expect(game.getByRole('img', { name: /^[abaft], / })).toHaveCount(5);
  await expect(game.getByRole('img', { name: 'empty' })).toHaveCount(25);
});

test('a stalled guess releases the keyboard without automatically resending', async ({ page }) => {
  await page.clock.install();
  const game = await openWordy(page);
  let release!: () => void;
  const held = new Promise<void>((resolve) => {
    release = resolve;
  });
  let writes = 0;
  await page.route('**/wordy/guess', async (route) => {
    writes++;
    await held;
    await route.abort();
  });
  for (const name of 'slate') await game.getByRole('button', { name, exact: true }).click();
  const sent = page.waitForRequest('**/wordy/guess');
  await game.getByRole('button', { name: 'Enter' }).click();
  await sent;
  // Playwright advances AbortSignal.timeout too. Cross the write's 15-second
  // deadline without also expiring the read that follows it.
  const reread = page.waitForResponse('**/wordy/today');
  await page.clock.fastForward(16_000);
  expect((await reread).ok()).toBe(true);
  await expect(game.getByRole('status')).toHaveText('Try again');
  await game.getByRole('button', { name: 'Delete' }).click();
  await expect(game.getByRole('img', { name: /^[slat]$/ })).toHaveCount(4);
  release();
  expect(writes).toBe(1);
});

test.describe('on a touch screen', () => {
  test.use({ hasTouch: true });

  test('a game has one bar: the way back, and a menu that a press on the game closes', async ({
    page,
  }) => {
    const game = await openWordy(page);
    await page.setViewportSize({ width: 390, height: 844 });
    const more = page.getByLabel('More', { exact: true });
    const leaderboard = page.getByRole('button', { name: 'Leaderboard' });
    await expect(page.getByRole('button', { name: 'Open navigation' })).toHaveCount(0);
    // The menu shows before the page hears it opened, which shuts the game off.
    const frame = page.locator('iframe[title="Wordy"]');
    const shut = page.locator('iframe[title="Wordy"][inert]');
    await more.tap();
    await expect(leaderboard).toBeVisible();
    await expect(shut).toHaveCount(1);
    // The game is a page of its own, whose presses this one never hears.
    const key = (await game.getByRole('button', { name: 'q', exact: true }).boundingBox())!;
    await page.touchscreen.tap(key.x + key.width / 2, key.y + key.height / 2);
    await expect(leaderboard).toBeHidden();
    await expect(game.getByRole('img', { name: 'q', exact: true })).toHaveCount(0);
    // Open, it has the keyboard, which goes back to the game with it closed.
    await expect(frame).toBeFocused();
    await more.tap();
    await expect(shut).toHaveCount(1);
    await expect(frame).not.toBeFocused();
    // Past its last item, too, the game isn't reached.
    const last = page.getByRole('button', { name: 'High contrast' });
    await last.focus();
    await page.keyboard.press('Tab');
    await expect(last).not.toBeFocused();
    await expect(frame).not.toBeFocused();
    await page.keyboard.press('Escape');
    await expect(leaderboard).toBeHidden();
    await expect(frame).toBeFocused();
    await more.tap();
    await leaderboard.tap();
    await expect(page.getByRole('dialog', { name: 'Leaderboard' })).toBeVisible();
    await page.keyboard.press('Escape');
    await page.getByRole('button', { name: 'Games' }).tap();
    await expect(page.getByRole('button', { name: 'Open navigation' })).toBeVisible();
  });

  test('six misses fit a short phone and reveal the answer', async ({ page }) => {
    const game = await openWordy(page);
    await page.setViewportSize({ width: 320, height: 640 });
    const enter = game.getByRole('button', { name: 'Enter' });
    await expect(enter).toBeInViewport({ ratio: 1 });
    // All six are legal guesses outside the daily answer pool.
    const words = ['furze', 'ovoid', 'dross', 'ennui', 'offal', 'sloop'];
    for (const [turn, word] of words.entries()) {
      if (turn === words.length - 1) {
        // Hold the last tile so even a slow run can observe the unfinished reveal.
        await game.getByRole('main').evaluate(() => {
          document.styleSheets[0]!.insertRule(
            'main [role="img"]:last-child { animation-play-state: paused !important }',
          );
        });
      }
      for (const letter of word)
        await game.getByRole('button', { name: new RegExp('^' + letter + '(,|$)') }).tap();
      await enter.tap();
      await expect(game.getByRole('img', { name: /^[a-z], / })).toHaveCount(5 * (turn + 1));
    }
    await expect(game.getByRole('button', { name: 'Share result' })).toHaveCount(0);
    await expect(game.getByText('The word was')).toHaveCount(0);
    // Switching to reduced motion cancels the animation and must release the result.
    await page.emulateMedia({ reducedMotion: 'reduce' });
    // Results replace the keyboard. Even a loss completes the day.
    await expect(enter).toHaveCount(0);
    await expect(game.getByText('1 day', { exact: true })).toBeVisible();
    const share = game.getByRole('button', { name: 'Share result' });
    await expect(share).toBeInViewport({ ratio: 1 });
    await share.tap();
    const dialog = page.getByRole('dialog', { name: 'Share result' });
    await expect(dialog.locator('pre')).toHaveText(
      /^Wordy #\d+ · X\/6\n\n(?:[⬛🟩🟨]{5}\n){6}\n🔥 1-day streak$/u,
    );
    // Exercise the denied and successful paths without touching the system clipboard.
    await page.evaluate(() => {
      let stored: string | undefined;
      Object.defineProperty(navigator, 'clipboard', {
        configurable: true,
        value: {
          writeText: (text: string) => {
            if (stored === undefined) {
              stored = '';
              return Promise.reject(new DOMException('Blocked', 'NotAllowedError'));
            }
            stored = text;
            return Promise.resolve();
          },
          readText: () => Promise.resolve(stored),
        },
      });
    });
    await dialog.getByRole('button', { name: 'Copy result' }).tap();
    await dialog.getByRole('button', { name: 'Retry copy' }).tap();
    expect(await page.evaluate(() => navigator.clipboard.readText())).toBe(
      await dialog.locator('pre').textContent(),
    );
    await expect(dialog.getByRole('button', { name: 'Copied' })).toBeVisible();
    await page.keyboard.press('Escape');
    await expect(game.getByRole('button', { name: 'Leaderboard', exact: true })).toHaveCount(0);
    const rank = game.getByRole('button', { name: /today's DSP leaderboard/ });
    await expect(rank).toBeInViewport({ ratio: 1 });
    await rank.tap();
    await expect(
      page.getByRole('dialog', { name: 'Leaderboard' }).getByRole('button', { name: 'My DSP' }),
    ).toHaveAttribute('aria-pressed', 'true');
    await page.keyboard.press('Escape');
    await expect(game.getByRole('status').getByRole('img', { name: /^[a-z]{5}$/ })).toBeVisible();
  });
});

test('a dictionary refusal during reconnect still picks up a newer turn', async ({ page }) => {
  const initial = page.waitForResponse('**/wordy/today');
  const game = await openWordy(page);
  const { day } = (await (await initial).json()) as Wordy;
  const letter = game.getByRole('button', { name: 'z', exact: true });
  for (let i = 0; i < 5; i++) await letter.click();
  await page.context().setOffline(true);
  let release!: () => void;
  const held = new Promise<void>((resolve) => {
    release = resolve;
  });
  let reads = 0;
  await page.route('**/wordy/today', async (route) => {
    if (++reads === 1) await held;
    await route.fulfill({
      json: {
        day,
        limit: 6,
        guesses: [{ word: 'crane', marks: ['right', 'right', 'right', 'right', 'right'] }],
        outcome: 'solved',
        number: 128,
        resetsAt: Date.parse('2030-03-11T07:00:00Z'),
        result: { points: 6, rank: 1, streak: 8 },
        answer: 'crane',
      } satisfies Wordy,
    });
  });
  const reading = page.waitForRequest('**/wordy/today');
  await page.context().setOffline(false);
  await reading;
  const refused = page.waitForResponse('**/wordy/guess');
  await game.getByRole('button', { name: 'Enter' }).click();
  expect((await refused).status()).toBe(422);
  await expect(game.getByText('Solved')).toBeVisible();
  release();
  await expect(game.getByRole('img', { name: 'z', exact: true })).toHaveCount(0);
});

async function openVault(page: Page) {
  await login(page);
  await openDsp(page, 'Northline Logistics');
  await page.getByRole('link', { name: 'Games', exact: true }).click();
  await page.getByRole('button', { name: 'Vault' }).click();
  const guide = page.getByRole('dialog', { name: 'How to play' });
  await expect(guide).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(guide).toBeHidden();
  return page.frameLocator('iframe[title="Vault"]');
}

test('Vault accepts guesses directly on the keypad and restores a draft and hint after a reload', async ({
  page,
}) => {
  const game = await openVault(page);
  const button = (name: string) => game.getByRole('button', { name, exact: true });
  await expect(game.getByText('6 attempts left')).toBeVisible();
  await button('Hint').click();
  await expect(game.getByRole('dialog', { name: 'Use a hint?' })).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(game.getByRole('dialog')).toHaveCount(0);
  await button('7').click();
  await button('Digit 1, 7').click();
  const second = await page.context().newPage();
  await second.goto(page.url());
  const other = second.frameLocator('iframe[title="Vault"]');
  await other.getByRole('button', { name: 'Digit 1, 7' }).click();
  await other.getByRole('button', { name: '8', exact: true }).click();
  await expect(other.getByRole('button', { name: 'Digit 1, 8' })).toBeVisible();
  await second.close();
  await button('Hint').click();
  await button('Reveal hint').click();
  const hint = game.getByRole('dialog', { name: 'Hint 1 of 3' });
  await expect(hint).toBeVisible();
  const fact = await hint.locator('p').innerText();
  await button('Got it').click();
  await expect(game.getByText(fact)).toHaveCount(0);
  await expect(button('Digit 1, 7')).toHaveAttribute('aria-pressed', 'true');
  await button('0').click();
  await expect(button('Digit 1, 0')).toBeVisible();
  await expect(game.getByRole('dialog')).toHaveCount(0);
  await button('Unlock').click();
  await expect(game.getByRole('alert')).toContainText('Enter four digits');
  await page.reload();
  await expect(button('Digit 1, 0')).toBeVisible();
  await button('Hints (1)').click();
  await expect(game.getByText(fact)).toBeVisible();
  await button('Close').click();
  await expect(game.getByText('6 attempts left')).toBeVisible();
  for (const digit of '012') await button(digit).click();
  await button('Unlock').click();
  await expect(game.getByRole('alert')).toContainText('Use four different digits');
  await expect(game.getByText('6 attempts left')).toBeVisible();
  await button('Digit 2, 0').click();
  await button('3').click();
  await button('Backspace').click();
  await expect(button('Digit 4')).toHaveAttribute('aria-pressed', 'true');
  await page.keyboard.press('4');
  await expect(button('Digit 4, 4')).toBeVisible();
  await page.keyboard.press('Backspace');
  // Reading the board again, as on reconnecting, holds nothing up: digits go in and a guess is
  // sent, and the older answer, once it comes, takes neither back.
  const read = held(page, '**/vault/today');
  await game.locator('main').evaluate(() => window.dispatchEvent(new Event('online')));
  await read.asked;
  await button('5').click();
  const guess = page.waitForRequest('**/api/dsp/games/vault/guess');
  await page.keyboard.press('Enter');
  expect((await guess).postDataJSON()).toMatchObject({ code: '0315', turn: 1 });
  await expect(game.locator('.vault-history .vault-tiles')).toHaveText('0315');
  const older = page.waitForResponse('**/vault/today');
  read.release();
  await (await older).finished();
  await expect(game.locator('.vault-history .vault-tiles')).toHaveText('0315');
});

test('Vault shows the code and streak after six misses, shares only counts and starts fresh at midnight', async ({
  page,
}) => {
  await page.clock.install({ time: new Date('2030-03-11T06:59:00Z') });
  const lost: Vault = {
    day: '2030-03-10',
    number: 5,
    limit: 6,
    hintLimit: 3,
    guesses: [
      { code: '2468', placed: 0, misplaced: 3 },
      { code: '6247', placed: 1, misplaced: 3 },
      { code: '4623', placed: 1, misplaced: 2 },
      { code: '4265', placed: 0, misplaced: 3 },
      { code: '6421', placed: 2, misplaced: 1 },
      { code: '6472', placed: 1, misplaced: 3 },
    ],
    answer: '6724',
    points: 0,
    streak: 4,
    hints: [],
    rank: 8,
    resetsAt: Date.parse('2030-03-11T07:00:00Z'),
    draftKey: 'member',
  };
  const fresh: Vault = {
    ...lost,
    number: 6,
    day: '2030-03-11',
    guesses: [],
    answer: null,
    points: null,
    rank: null,
    resetsAt: Date.parse('2030-03-12T07:00:00Z'),
  };
  let today = lost;
  await page.route('**/vault/today', (route) => route.fulfill({ json: today }));
  const game = await openVault(page);
  await expect(game.getByRole('button', { name: "#8, today's DSP leaderboard" })).toBeVisible();
  await page.setViewportSize({ width: 320, height: 640 });
  await expect(game.getByText('The code was')).toBeVisible();
  await expect(game.getByRole('img', { name: '6724' })).toHaveText('6724');
  await expect(game.getByText('4 days')).toBeVisible();
  await expect(game.getByText(/Next Vault/)).toContainText(/00:00:\d\d/);
  await expect(game.getByText(/Next Vault/)).toBeInViewport({ ratio: 1 });
  await game.getByRole('button', { name: 'Share result' }).click();
  const sharing = page.getByRole('dialog', { name: 'Share result' });
  await expect(sharing.locator('pre')).toHaveText(
    'Vault #005 · X/6 🟨🟨🟨⬛ 🟩🟨🟨🟨 🟩🟨🟨⬛ 🟨🟨🟨⬛ 🟩🟩🟨⬛ 🟩🟨🟨🟨 0 points · 0 hints',
  );
  today = fresh;
  await page.clock.fastForward(61_000);
  await expect(sharing).toBeHidden();
  await expect(game.getByText('6 attempts left')).toBeVisible();
  await expect(game.getByRole('img', { name: '6724' })).toHaveCount(0);
  await page.route('**/vault/guess', (route) => {
    today = {
      ...fresh,
      guesses: [{ code: '0123', placed: 4, misplaced: 0 }],
      answer: '0123',
      points: 10,
      streak: 5,
      rank: 1,
    };
    return route.fulfill({ json: today });
  });
  for (const digit of '0123') await game.getByRole('button', { name: digit, exact: true }).click();
  await game.getByRole('button', { name: 'Unlock' }).click();
  await expect(game.getByText('Opened in 1/6')).toBeVisible();
  await expect(game.getByRole('img', { name: '0123' })).toHaveText('0123');
  await expect(game.getByText('5 days')).toBeVisible();
  await expect(game.getByText('+10')).toBeVisible();
});

async function openCategories(page: Page) {
  await login(page);
  await openDsp(page, 'Northline Logistics');
  await page.getByRole('link', { name: 'Games', exact: true }).click();
  await page.getByRole('button', { name: 'Categories' }).click();
  await expect(page.getByRole('dialog', { name: 'How to play' })).toBeVisible();
  await page.keyboard.press('Escape');
  return page.frameLocator('iframe[title="Categories"]');
}

test('a game keeps its name in the middle of the page, with its buttons in a menu where they would push it aside', async ({
  page,
}) => {
  // The game with the most beside its name.
  await openCategories(page);
  const name = page.getByRole('heading', { name: /^Categories #\d+$/, level: 1 });
  await expect(name).toBeVisible();
  const frame = page.locator('iframe[title="Categories"]');
  const leaderboard = page.getByRole('button', { name: 'Leaderboard' });
  const middle = async (part: Locator) => {
    const box = (await part.boundingBox())!;
    return box.x + box.width / 2;
  };
  for (const [width, beside] of [
    [1440, true],
    [1280, true],
    [1024, false],
    [390, false],
    [320, false],
  ] as const) {
    await page.setViewportSize({ width, height: 844 });
    await expect(leaderboard).toBeVisible({ visible: beside });
    expect(Math.abs((await middle(name)) - (await middle(frame)))).toBeLessThan(1);
    if (beside) continue;
    await page.getByLabel('More', { exact: true }).click();
    await expect(leaderboard).toBeVisible();
    await page.keyboard.press('Escape');
  }
});

test('Categories preserves a selection through shuffle and recovers a saved turn after a lost reply', async ({
  page,
}) => {
  const game = await openCategories(page);
  const tiles = game.getByRole('group', { name: 'Puzzle' }).getByRole('button', { pressed: false });
  await expect(tiles).toHaveCount(16);
  const first = tiles.first();
  await first.dispatchEvent('pointerdown', { pointerId: 5 });
  await first.dispatchEvent('pointercancel', { pointerId: 5 });
  await expect(game.getByRole('button', { pressed: true })).toHaveCount(0);
  for (let i = 0; i < 4; i++) await tiles.first().click();
  const selected = game.getByRole('button', { pressed: true });
  const chosen = await selected.allTextContents();
  // Exact, as five of the puzzles have a tile that says SHUFFLE.
  await game.getByRole('button', { name: 'Shuffle', exact: true }).click();
  expect((await selected.allTextContents()).sort()).toEqual(chosen.sort());
  await page.route('**/games/categories/guess', async (route) => {
    const response = await route.fetch();
    expect(response.ok()).toBe(true);
    await route.abort();
  });
  const recovery = page.waitForResponse('**/games/categories/today');
  await game.getByRole('button', { name: 'Submit' }).click();
  const saved = (await (await recovery).json()) as Categories;
  expect(saved.turn).toBe(1);
  if (saved.mistakes) {
    await expect(game.getByText(saved.oneAway ? 'One away!' : 'Try again')).toBeVisible();
    await expect(game.getByRole('img', { name: '3' })).toBeVisible();
    expect((await selected.allTextContents()).sort()).toEqual(chosen);
  } else {
    await expect(selected).toHaveCount(0);
    await expect(game.getByText('1 of 4')).toBeVisible();
  }
  await page.getByRole('button', { name: 'Statistics' }).click();
  await expect(
    page.getByRole('dialog', { name: 'Statistics' }).getByText('Played').locator('..'),
  ).toContainText('1');
});

test('Categories keeps a word whole on a phone', async ({ page }) => {
  const words = ['CROSSWORD', 'BOARDWALK', 'MIDNIGHT', 'WHAMMY BAR', 'PAPERWORK', 'COMMANDER'];
  const rest = ['OAK', 'PINE', 'FIR', 'ELM', 'ASH', 'YEW', 'BAY', 'BOX', 'FIG', 'NUT'];
  await page.route('**/categories/today', async (route) => {
    const today = (await (await route.fetch()).json()) as Categories;
    await route.fulfill({ json: { ...today, tiles: [...words, ...rest] } satisfies Categories });
  });
  const game = await openCategories(page);
  /** How many lines each word of a tile is on. */
  const lines = (tile: Locator) =>
    tile.evaluate((button) => {
      const text = button.firstChild!;
      return [...text.textContent!.matchAll(/\S+/g)].map(({ index, 0: word }) => {
        const range = document.createRange();
        range.setStart(text, index);
        range.setEnd(text, index + word.length);
        return new Set([...range.getClientRects()].map((box) => box.top)).size;
      });
    });
  await page.setViewportSize({ width: 360, height: 780 });
  await expect.poll(() => game.locator('html').evaluate(() => innerWidth)).toBeLessThan(360);
  for (const [i, word] of words.entries())
    expect(await lines(game.locator(`[data-tile="${i}"]`)), word).toEqual(
      word.split(' ').map(() => 1),
    );
});

test('Categories reveals the last two groups and downloads a spoiler-free result', async ({
  page,
}) => {
  const today: Categories = {
    day: '2030-03-10',
    number: 42,
    resetsAt: Date.parse('2030-03-11T07:00:00Z'),
    tiles: [
      'OAK',
      'PINE',
      'FIR',
      'ELM',
      'MARS',
      'EARTH',
      'SATURN',
      'VENUS',
      'EAST',
      'SPADE',
      'WEST',
      'CLUB',
      'NORTH',
      'HEART',
      'SOUTH',
      'DIAMOND',
    ],
    turn: 2,
    mistakes: 0,
    oneAway: false,
    lastGuess: [4, 5, 6, 7],
    groups: [
      { title: 'Trees', level: 0, tiles: [0, 1, 2, 3], solved: true },
      { title: 'Planets', level: 1, tiles: [4, 5, 6, 7], solved: true },
    ],
    result: null,
  };
  await page.route('**/categories/today', (route) => route.fulfill({ json: today }));
  await page.route('**/categories/guess', (route) => {
    expect(route.request().postDataJSON()).toMatchObject({ tiles: [9, 11, 13, 15] });
    today.turn = 4;
    today.lastGuess = [8, 10, 12, 14];
    today.groups.push(
      { title: 'Card suits', level: 3, tiles: [9, 11, 13, 15], solved: true },
      { title: 'Directions', level: 2, tiles: today.lastGuess, solved: true },
    );
    today.result = {
      points: 100,
      rank: 1,
      streak: 7,
      history: [
        [0, 0, 0, 0],
        [1, 1, 1, 1],
        [3, 3, 3, 3],
        [2, 2, 2, 2],
      ],
    };
    return route.fulfill({ json: today });
  });
  const game = await openCategories(page);
  for (const name of ['SPADE', 'CLUB', 'HEART', 'DIAMOND']) {
    await game.getByRole('button', { name, exact: true }).click();
  }
  await game.getByRole('button', { name: 'Submit' }).click();
  await expect(game.getByText('Card suits')).toBeVisible();
  await expect(game.getByText('Directions')).toBeVisible();
  await expect(game.getByText('Perfect!')).toBeVisible();
  await game.getByRole('button', { name: 'Share result' }).click();
  const share = page.getByRole('dialog', { name: 'Share result' });
  await expect(share.getByRole('img')).toHaveAccessibleName(
    'Categories #42 · 4/4 🟨🟨🟨🟨 🟩🟩🟩🟩 🟪🟪🟪🟪 🟦🟦🟦🟦 100 pts · 7-day streak',
  );
  const download = page.waitForEvent('download');
  await share.getByRole('button', { name: 'Save image' }).click();
  const image = await download;
  expect(image.suggestedFilename()).toBe('Categories-42.png');
  expect(await image.failure()).toBeNull();
  await page.keyboard.press('Escape');
  await page.getByRole('button', { name: 'High contrast' }).click();
  await game.getByRole('button', { name: 'Share result' }).click();
  await expect(share.getByRole('img')).toHaveAccessibleName(/●●●●/);
  await expect(share.getByRole('button', { name: 'Save image' })).toBeEnabled();
});

test.describe('Slice', () => {
  test.use({ hasTouch: true });
  test('cuts with two clicks or a swipe, never with a tap or a cancelled one, and keeps a cut it could not save', async ({
    page,
  }) => {
    await login(page);
    await openDsp(page, 'Northline Logistics');
    await page.getByRole('link', { name: 'Games', exact: true }).click();
    await page.getByRole('button', { name: 'Slice' }).click();
    await expect(page.getByRole('dialog', { name: 'How to play' })).toBeVisible();
    await page.keyboard.press('Escape');
    const game = page.frameLocator('iframe[title="Slice"]');
    const board = game.getByRole('img', { name: /^Cut/ });
    const [start, line] = [board.locator('circle'), board.locator('line')];
    const next = game.getByRole('button', { name: 'Next shape' });
    const at = async (x: number, y: number) => {
      const box = (await board.boundingBox())!;
      return { x: box.x + box.width * x, y: box.y + box.height * y };
    };
    const mouse = async (x: number, y: number) => {
      const point = await at(x, y);
      await page.mouse.move(point.x, point.y);
    };
    const click = async (x: number, y: number) => {
      await mouse(x, y);
      await page.mouse.down();
      await page.mouse.up();
    };
    const cdp = await page.context().newCDPSession(page);
    const touch = async (
      type: 'touchStart' | 'touchMove' | 'touchEnd' | 'touchCancel',
      x = 0,
      y = 0,
    ) => {
      const touchPoints = type.endsWith('Start') || type.endsWith('Move') ? [await at(x, y)] : [];
      await cdp.send('Input.dispatchTouchEvent', { type, touchPoints });
    };
    await expect(board).toBeVisible();

    // A start can be taken back, and a line beside the shape costs nothing.
    await click(0.02, 0.5);
    await expect(start).toBeVisible();
    await mouse(0.9, 0.5);
    await expect(line).toHaveCount(1);
    await page.keyboard.press('Escape');
    await expect(start).toBeHidden();
    await click(0.02, 0.5);
    await click(0.02, 0.5);
    await expect(start).toBeHidden();
    await click(0.02, 0.01);
    await click(0.98, 0.01);
    await expect(start).toBeHidden();
    await touch('touchStart', 0.5, 0.5);
    await touch('touchEnd');
    await touch('touchStart', 0.02, 0.5);
    await touch('touchMove', 0.9, 0.5);
    await expect(line).toHaveCount(1);
    await touch('touchCancel');
    await expect(line).toHaveCount(0);
    await expect(game.getByText('Round 1')).toBeVisible();
    await expect(next).toBeHidden();

    // The first request never arrives. The second is kept, but its answer is lost once they
    // have gone on to the next shape.
    let posts = 0;
    let lose!: () => void;
    const wentOn = new Promise<void>((resolve) => (lose = resolve));
    await page.route(
      '**/slice/cut',
      async (route) => {
        if (++posts === 2) {
          expect((await route.fetch()).ok()).toBe(true);
          await wentOn;
        }
        await route.abort();
      },
      { times: 2 },
    );
    await click(0.02, 0.5);
    await click(0.98, 0.5);
    await expect(game.getByRole('alert')).toBeVisible();
    const points = await game.getByRole('status').textContent();
    await game.getByRole('button', { name: 'Retry' }).click();
    await expect(next).toBeVisible();
    await expect(game.getByRole('status')).toHaveText(points!);
    await next.click();
    lose();

    await expect(game.getByText('Round 2')).toBeVisible();
    await touch('touchStart', 0.5, 0.02);
    await touch('touchMove', 0.5, 0.9);
    await touch('touchEnd');
    for (let round = 3; round <= 5; round++) {
      await next.click();
      await expect(game.getByText(`Round ${round}`)).toBeVisible();
      await click(0.02, 0.5);
      await click(0.98, 0.5);
    }
    await game.getByRole('button', { name: 'View results' }).click();

    await expect(
      game.getByRole('button', { name: `Round 1, Half, ${points!.split(' ')[0]}` }),
    ).toBeVisible();
    await game.getByRole('button', { name: 'Share result' }).click();
    const share = page.getByRole('dialog', { name: 'Share result' });
    await expect(share.getByRole('img')).toHaveAccessibleName(
      /^✂️ Slice #\d+ · \d+\/500 \d+ · \d+ · \d+ · \d+ · \d+ 🏆 Best \d+ · 🔥 1 day$/,
    );
    const download = page.waitForEvent('download');
    await share.getByRole('button', { name: 'Save image' }).click();
    expect((await download).suggestedFilename()).toMatch(/^Slice-\d+\.png$/);
    await page.reload();
    await expect(game.getByRole('button', { name: /^Round 5, Fifth/ })).toBeVisible();
  });
});

test.describe('Pin City', () => {
  test.use({ hasTouch: true });
  test('pins a city with a click, a tap or a drag, and keeps a pin it could not save', async ({
    page,
  }) => {
    await login(page);
    await openDsp(page, 'Northline Logistics');
    await page.getByRole('link', { name: 'Games', exact: true }).click();
    await page.getByRole('button', { name: 'Pin City' }).click();
    const guide = page.getByRole('dialog', { name: 'How to play' });
    await expect(guide.getByText('Closer is better')).toBeVisible();
    await page.keyboard.press('Escape');
    const game = page.frameLocator('iframe[title="Pin City"]');
    const map = game.getByRole('img', { name: /^Where’s .+\?$/ });
    const [pin, lens] = [game.locator('.pin'), game.locator('.lens')];
    const lock = game.getByRole('button', { name: 'Lock in' });
    const next = game.getByRole('button', { name: 'Next city' });
    const at = async (x: number, y: number) => {
      const box = (await map.boundingBox())!;
      return { x: box.x + box.width * x, y: box.y + box.height * y };
    };
    /** How far across the map the pin's point is. */
    const across = () => pin.evaluate((drawn: SVGElement) => parseFloat(drawn.style.left) / 100);
    const click = async (x: number, y: number) => {
      const point = await at(x, y);
      await page.mouse.click(point.x, point.y);
    };
    const cdp = await page.context().newCDPSession(page);
    const touch = async (type: 'touchStart' | 'touchMove' | 'touchEnd', x = 0, y = 0) =>
      cdp.send('Input.dispatchTouchEvent', {
        type,
        touchPoints: type === 'touchEnd' ? [] : [await at(x, y)],
      });

    // Nothing to lock in until there is a pin, which can still be moved.
    await expect(lock).toBeDisabled();
    await click(0.3, 0.4);
    await expect(lock).toBeEnabled();
    expect(await across()).toBeCloseTo(0.3, 1);
    const [from, to] = [await at(0.3, 0.4), await at(0.6, 0.5)];
    await page.mouse.move(from.x, from.y);
    await page.mouse.down();
    await page.mouse.move(to.x, to.y, { steps: 3 });
    await page.mouse.up();
    expect(await across()).toBeCloseTo(0.6, 1);
    await expect(lens).toBeHidden();
    // A finger sees what is under it, and dragged past the edge leaves the pin on it.
    await touch('touchStart', 0.5, 0.5);
    await expect(lens).toBeVisible();
    await touch('touchMove', 1.02, 0.5);
    await touch('touchEnd');
    await expect(lens).toBeHidden();
    expect(await across()).toBe(1);
    // On a phone on its side the map is at the top of the page, with no room above the finger.
    const size = page.viewportSize()!;
    await page.setViewportSize({ width: 844, height: 390 });
    for (const x of [0.1, 0.95]) {
      await touch('touchStart', x, 0.05);
      await expect(lens).toBeInViewport({ ratio: 1 });
      await touch('touchEnd');
    }
    await page.setViewportSize(size);
    await click(0.5, 0.5);

    // The first request never arrives. The second is kept, but its answer is lost.
    let posts = 0;
    await page.route(
      '**/pin-city/pin',
      async (route) => {
        if (++posts === 2) expect((await route.fetch()).ok()).toBe(true);
        await route.abort();
      },
      { times: 2 },
    );
    await lock.click();
    await expect(game.getByRole('alert')).toBeVisible();
    await expect(next).toBeHidden();
    expect(await across()).toBeCloseTo(0.5, 1);
    await game.getByRole('button', { name: 'Retry' }).click();
    await expect(next).toBeVisible();
    await expect(game.getByRole('status')).toHaveText(/^\d+ \/ 100$/);
    await expect(game.getByText(/^\d+ miles? off$/)).toBeVisible();
    const points = (await game.getByRole('status').textContent())!.split(' ')[0];

    for (let round = 2; round <= 5; round++) {
      await next.click();
      await expect(game.getByText(`Round ${round}`)).toBeVisible();
      await expect(lock).toBeDisabled();
      await click(0.5, 0.5);
      await lock.click();
    }
    await game.getByRole('button', { name: 'View results' }).click();
    await expect(pin).toHaveCount(5);
    const first = game.getByRole('button', { name: new RegExp(`^Round 1, .+, ${points} points$`) });
    await first.click();
    await expect(first).toHaveAttribute('aria-pressed', 'true');
    await game.getByRole('button', { name: 'Share result' }).click();
    const share = page.getByRole('dialog', { name: 'Share result' });
    await expect(share.getByRole('img')).toHaveAccessibleName(
      /^📍 Pin City #\d+ · \d+\/500 \d+ · \d+ · \d+ · \d+ · \d+ 🏆 Best \d+ · 🔥 1 day$/,
    );
    const download = page.waitForEvent('download');
    await share.getByRole('button', { name: 'Save image' }).click();
    expect((await download).suggestedFilename()).toMatch(/^Pin City-\d+\.png$/);
    await page.reload();
    await expect(first).toBeVisible();
  });
});
