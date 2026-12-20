import { test, expect, login, openDsp } from '../../../../core/shell/tests/support/fixtures.js';

// The seeded DSP has every feature switched on, and its owner holds every permission.

test('a member opens a game from the library and plays it from the keyboard', async ({ page }) => {
  await login(page);
  await openDsp(page, 'Northline Logistics');
  await page.getByRole('link', { name: 'Games', exact: true }).click();
  await expect(page.getByRole('heading', { name: 'Games', level: 1 })).toBeVisible();
  await page.getByRole('button', { name: 'Daily Word' }).click();

  // The game is a page of its own in a frame, which has the keyboard once it has drawn.
  const game = page.frameLocator('iframe[title="Daily Word"]');
  await expect(game.getByRole('button', { name: 'Enter' })).toBeVisible();
  await expect(page.locator('iframe[title="Daily Word"]')).toBeFocused();
  await page.keyboard.type('crane');
  await page.keyboard.press('Enter');
  // The server marks the guess: each letter in its place, elsewhere, or not in the word.
  const marked = /^[crane], (in the right place|in the word, elsewhere|not in the word)$/;
  await expect(game.getByRole('img', { name: marked })).toHaveCount(5);

  await page.getByRole('button', { name: 'Games' }).click();
  await expect(page.getByRole('heading', { name: 'Games', level: 1 })).toBeVisible();
});
