import type { Page } from '@playwright/test';
import { test, expect, login, openDsp } from '../../../../core/shell/tests/support/fixtures.js';

// The seeded DSP has every feature switched on, and its owner holds every permission.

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
  await expect(page.getByRole('heading', { name: 'Games', level: 1 })).toBeVisible();
  await page.getByRole('button', { name: 'Wordy' }).click();

  // Their first time in a game, it says how it is played by itself.
  const guide = page.getByRole('dialog', { name: 'How to play' });
  await expect(guide.getByText('Guess the word in six tries.')).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(guide).toBeHidden();

  // The game is a page of its own in a frame, which has the keyboard once it has drawn.
  const game = page.frameLocator('iframe[title="Wordy"]');
  await expect(game.getByRole('button', { name: 'Enter' })).toBeVisible();
  await expect(page.locator('iframe[title="Wordy"]')).toBeFocused();
  await page.keyboard.type('crane');
  await page.keyboard.press('Enter');
  // The server marks the guess: each letter in its place, elsewhere, or not in the word.
  const marked = /^[crane], (in the right place|in the word, elsewhere|not in the word)$/;
  await expect(game.getByRole('img', { name: marked })).toHaveCount(5);

  await page.getByRole('button', { name: 'Games' }).click();
  await expect(page.getByRole('heading', { name: 'Games', level: 1 })).toBeVisible();

  // Only that once: opened again, on a page loaded anew, it waits to be asked.
  await page.reload();
  await page.getByRole('button', { name: 'Wordy' }).click();
  await expect(page.locator('iframe[title="Wordy"]')).toBeFocused();
  await expect(guide).toBeHidden();
  await page.getByRole('button', { name: 'How to play' }).click();
  await expect(guide).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(guide).toBeHidden();

  // A direct link to a different game keeps the library mounted.
  await page.evaluate(() => {
    location.hash = location.hash.replace('game=wordy', 'game=huey');
  });
  await expect(page.locator('iframe[title="Huey"]')).toBeVisible();
  await expect(guide).toBeVisible();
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

  // Offline, a choice shows nothing of the one before it: its own players can't be read.
  await page.context().setOffline(true);
  await board.getByRole('button', { name: 'My DSP' }).click();
  await expect(board.getByRole('status')).toContainText('offline');
  await expect(players).toHaveCount(0);
  await page.context().setOffline(false);
  await expect(players).toHaveCount(4);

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
  const prior = await output.inputValue();
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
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
  for (let i = 0; i < 5; i++) {
    const chosen = await output.inputValue();
    await reveal.click();
    await expect(game.locator('.pair code').first()).toHaveText(chosen);
    await expect(game.getByText('Target', { exact: true })).toBeVisible();
    await game.getByRole('button', { name: i === 4 ? 'View results' : 'Next color' }).click();
  }
  await expect(game.getByRole('img')).toHaveCount(10);
  await page.reload();
  await expect(game.getByRole('img')).toHaveCount(10);
  await game.getByRole('button', { name: 'Leaderboard' }).click();
  await expect(page.getByRole('dialog', { name: 'Leaderboard' })).toBeVisible();
});
