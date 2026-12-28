import { test, expect, login } from '../../../../core/shell/tests/support/fixtures.js';

test('a comparison survives drilling into a state and a cancelled pan cannot keep moving the map', async ({
  page,
}) => {
  await login(page);
  await page.getByRole('link', { name: 'Map Data', exact: true }).click();
  await page.getByRole('tab', { name: 'Changes', exact: true }).click();
  await page.getByRole('combobox', { name: 'From date' }).selectOption({ index: 3 });
  await page.getByRole('combobox', { name: 'Region' }).selectOption('CA');
  await page.getByRole('button', { name: 'View buildings' }).click();
  await expect(page.getByRole('combobox', { name: 'From date' })).toHaveValue('3');
  await page.getByRole('button', { name: 'Before & after' }).click();
  const slider = page.getByRole('slider', { name: 'Compare days' });
  await slider.press('ArrowRight');
  await expect(slider).toHaveValue('48');
  await page.getByRole('button', { name: 'Zoom in' }).click();
  const map = page.locator('.md-surface');
  const svg = map.locator('svg').first();
  const view = () => svg.getAttribute('viewBox');
  const prior = await view();
  const pointer = {
    pointerId: 1,
    isPrimary: true,
    clientX: 35,
    clientY: 30,
    button: 0,
    buttons: 1,
  };
  await map.dispatchEvent('pointerdown', pointer);
  await map.dispatchEvent('pointercancel', pointer);
  await map.dispatchEvent('pointermove', { ...pointer, clientX: 90 });
  expect(await view()).toBe(prior);
  await page.setViewportSize({ width: 390, height: 844 });
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
});
