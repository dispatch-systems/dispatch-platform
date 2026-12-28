import { mkdirSync } from 'node:fs';
import { join } from 'node:path';
import { gzipSync } from 'node:zlib';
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
      42,
      'CA',
      'Test area',
      JSON.stringify([
        [days[0], 1, 0, 1],
        [days[2], 1, 1, 1],
      ]),
    );
    db.prepare('INSERT INTO details VALUES(?,?)').run(42, gzipSync(JSON.stringify(block)));
  });
  let requests = 0;
  page.on('request', (r) => {
    if (r.url().includes('/api/platform/map-data?tile=')) requests++;
  });
  await login(page);
  await page.goto('/#map-data?tab=buildings&state=CA');
  await expect(page.locator('.md-address')).toHaveText('123 Sample St');
  await page.getByRole('button', { name: 'Before & after' }).click();
  await page.getByRole('slider', { name: 'Compare days' }).press('ArrowRight');
  await page.getByRole('button', { name: 'Zoom in' }).click();
  await page.getByRole('button', { name: 'Previous day' }).click();
  await expect(page.locator('.md-address')).toHaveText('Building 1');
  await page.getByRole('button', { name: 'Next day' }).click();
  await expect(page.locator('.md-address')).toHaveText('123 Sample St');
  expect(requests).toBe(1);
});
