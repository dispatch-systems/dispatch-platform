import { mkdirSync } from 'node:fs';
import { join } from 'node:path';
import { gzipSync } from 'node:zlib';
import { test, expect, login, atPage } from '../../../../core/shell/tests/support/fixtures.js';

test('a comparison survives drilling into a state, changing layers and cancelling the divider', async ({
  page,
}) => {
  await login(page);
  await page.getByRole('link', { name: 'Map Data', exact: true }).click();
  await atPage(page, 'platform:map-data');
  await page.getByRole('tab', { name: 'Changes', exact: true }).click();
  await page.getByRole('combobox', { name: 'From date' }).selectOption({ index: 3 });
  await page.getByRole('combobox', { name: 'Region' }).selectOption('CA');
  const map = page.locator('.md-surface');
  await page.getByRole('button', { name: 'View buildings' }).click();
  await expect(map).toHaveAttribute('data-layer', 'buildings');
  await expect(page.getByRole('combobox', { name: 'From date' })).toHaveValue('3');
  await page.getByRole('button', { name: 'Before & after' }).click();
  const slider = page.getByRole('slider', { name: 'Compare days' });
  await slider.press('ArrowRight');
  await expect(slider).toHaveValue('51');
  await page.getByRole('button', { name: 'Building list' }).click();
  await page.locator('.md-item').first().click();
  await expect(page.getByRole('button', { name: 'Close building' })).toBeVisible();
  await page.getByRole('button', { name: 'Zoom in' }).click();
  await page.getByRole('tab', { name: 'Coverage', exact: true }).click();
  await expect(map).toHaveAttribute('data-layer', 'buildings');
  await slider.dispatchEvent('pointerdown', { pointerId: 1, isPrimary: true, buttons: 1 });
  await slider.dispatchEvent('pointercancel', { pointerId: 1, isPrimary: true });
  await slider.dispatchEvent('pointermove', { pointerId: 1, clientX: 20, clientY: 20 });
  await expect(slider).toHaveValue('51');
  await expect(page.getByRole('button', { name: 'Close building' })).toBeVisible();
  await page.getByRole('button', { name: 'Reset map' }).click();
  await expect(map).toHaveAttribute('data-layer', 'states');
  await page.setViewportSize({ width: 390, height: 844 });
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
});

test('date, swipe and zoom reuse the loaded building history', async ({ page, dispatch }) => {
  const days = ['2026-12-24', '2026-12-25', '2026-12-26'];
  const block = {
    roads: [],
    roofs: [
      [
        'M2000 2000h96v96h-96Z',
        2048,
        2048,
        [
          [days[0], ['number', '123', '', 'Public map', true]],
          [days[2], ['direct', '123', '123 Sample St', 'Public map', true]],
        ],
      ],
    ],
  };
  mkdirSync(join(dispatch.root, 'data/preview/route-maps'), { recursive: true });
  dispatch.database('data/preview/route-maps/history.sqlite', (db) => {
    db.exec(
      'CREATE TABLE days(day TEXT PRIMARY KEY,report TEXT); CREATE TABLE cells(id INTEGER PRIMARY KEY,state TEXT,name TEXT,series TEXT); CREATE TABLE details(id INTEGER PRIMARY KEY,data BLOB)',
    );
    const add = db.prepare('INSERT INTO days VALUES(?,?)');
    for (const day of days)
      add.run(
        day,
        JSON.stringify({
          day,
          shared: '',
          cells: 1,
          states: { CA: [1, Number(day === days[2]), 1] },
        }),
      );
    db.prepare('INSERT INTO cells VALUES(?,?,?,?)').run(
      45291906,
      'CA',
      'Test area',
      JSON.stringify([
        [days[0], 1, 0, 1],
        [days[2], 1, 1, 1],
      ]),
    );
    db.prepare('INSERT INTO details VALUES(?,?)').run(45291906, gzipSync(JSON.stringify(block)));
  });
  let requests = 0;
  page.on('request', (r) => {
    if (r.url().includes('/api/platform/map-data?tile=')) requests++;
  });
  await login(page);
  await page.goto('/#map-data?tile=45291906');
  await atPage(page, 'platform:map-data');
  await expect(page.locator('.md-stats')).toContainText('In view · 1');
  await page.locator('.md-surface').click();
  await expect(page.locator('.md-address')).toHaveText('123 Sample St');
  await page.getByRole('button', { name: 'Before & after' }).click();
  await page.getByRole('slider', { name: 'Compare days' }).press('ArrowRight');
  await page.getByRole('button', { name: 'Zoom in' }).click();
  await page.getByRole('button', { name: 'Previous day' }).click();
  await expect(page.locator('.md-address')).toHaveText('Number 123');
  await page.getByRole('button', { name: 'Next day' }).click();
  await expect(page.locator('.md-address')).toHaveText('123 Sample St');
  expect(requests).toBe(1);
  await page.getByRole('button', { name: 'Before & after' }).click();
  await page.getByRole('button', { name: 'Close building' }).click();
  await page.locator('.md-surface').hover();
  await page.mouse.wheel(0, 2800);
  await expect(page.locator('.md-surface')).toHaveAttribute('data-layer', 'areas');
  await page.locator('.md-surface').click();
  await expect(page.locator('.md-stats')).toContainText('In view · 1');
  expect(requests).toBe(1);
});
