import { test, expect, login, openDsp } from '../../../../core/shell/tests/support/fixtures.js';

// The seeded DSP has every feature switched on, and its owner holds every permission.

test('a member opens a game from the library, is shown how to play it once, and plays it from the keyboard', async ({
  page,
}) => {
  await login(page);
  await openDsp(page, 'Northline Logistics');
  await page.getByRole('link', { name: 'Games', exact: true }).click();
  await expect(page.getByRole('heading', { name: 'Games', level: 1 })).toBeVisible();
  const kept = page.waitForResponse((answer) =>
    answer.url().endsWith('/api/dsp/preferences/games.introduced'),
  );
  await page.getByRole('button', { name: 'Wordy' }).click();

  // Their first time in a game, it says how it is played by itself, and keeps that it did.
  const guide = page.getByRole('dialog', { name: 'How to play' });
  await expect(guide).toBeVisible();
  expect((await kept).ok()).toBe(true);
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
});
