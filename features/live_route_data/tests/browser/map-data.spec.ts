import { mkdirSync, readFileSync } from 'node:fs';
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
      [
        'M4000 2000h82v96h-82Z',
        4041,
        2048,
        [[days[0], ['direct', '14-7', '14-7 Edge Ave, Test City', 'Public map', true]]],
      ],
    ],
  };
  mkdirSync(join(dispatch.root, 'data/preview/route-maps'), { recursive: true });
  dispatch.database('data/preview/route-maps/history.sqlite', (db) => {
    db.exec(
      'CREATE TABLE days(day TEXT PRIMARY KEY,report TEXT); CREATE TABLE cells(id INTEGER PRIMARY KEY,state TEXT,name TEXT,series TEXT); CREATE TABLE details(id INTEGER PRIMARY KEY,data BLOB); CREATE TABLE places(term TEXT COLLATE NOCASE, id INTEGER, low INTEGER, high INTEGER)',
    );
    db.prepare('INSERT INTO places VALUES(?,?,?,?)').run('Edge Ave, Test City', 45291906, 14, 14);
    db.prepare('INSERT INTO cells VALUES(?,?,?,?)').run(
      45291906 + 16384,
      'CA',
      'East',
      JSON.stringify([[days[0], 1, 1, 1]]),
    );
    const east = {
      roads: [],
      roofs: [
        [
          'M10 2000h60v96h-60Z',
          40,
          2048,
          [[days[0], ['direct', '21', '21 Edge Ave, Test City', 'Public map', true]]],
        ],
      ],
    };
    db.prepare('INSERT INTO details VALUES(?,?)').run(
      45291906 + 16384,
      gzipSync(JSON.stringify(east)),
    );
    const add = db.prepare('INSERT INTO days VALUES(?,?)');
    for (const day of days)
      add.run(
        day,
        JSON.stringify({
          day,
          shared: '',
          cells: 2,
          states: { CA: [3, 2 + Number(day === days[2]), 3] },
        }),
      );
    db.prepare('INSERT INTO cells VALUES(?,?,?,?)').run(
      45291906,
      'CA',
      'Test area',
      JSON.stringify([
        [days[0], 2, 1, 2],
        [days[2], 2, 2, 2],
      ]),
    );
    db.prepare('INSERT INTO details VALUES(?,?)').run(45291906, gzipSync(JSON.stringify(block)));
  });
  // A measured sample uses an offline street layer between the state and
  // individual roofs. An area percentage by itself leaves the map blank.
  const streets = readFileSync(new URL('../../frontend/map/tiles/2893_5980.pbf', import.meta.url));
  dispatch.database('data/preview/route-maps/backdrop.sqlite', (db) => {
    db.exec('CREATE TABLE streets(z INTEGER,x INTEGER,y INTEGER,data BLOB,PRIMARY KEY(z,x,y))');
    db.prepare('INSERT INTO streets VALUES(13,1382,3265,?)').run(streets);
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
  const surface = page.locator('.md-surface');
  await expect(surface).toHaveAttribute('data-zoom', '18');
  // MapLibre limits each wheel frame to one zoom level.
  for (const level of [17, 16, 15, 14]) {
    await page.mouse.wheel(0, 2800);
    await expect(surface).toHaveAttribute('data-zoom', String(level));
  }
  await expect(page.locator('.md-surface')).toHaveAttribute('data-layer', 'areas');
  await expect(page.locator('.md-stats')).toContainText('Visible areas · 3');
  const context = page.waitForResponse(
    (r) => r.url().includes('/api/platform/map-data?street=13&x=1382&y=3265') && r.ok(),
  );
  await page.mouse.wheel(0, 2800);
  await expect(surface).toHaveAttribute('data-zoom', '13');
  await expect(page.locator('.md-stats')).toContainText('Visible areas · 3');
  expect(await (await context).body()).toEqual(streets);
  // A street range can contain a different hyphenated address. A candidate
  // without a matching roof must leave the owner on the same comparison.
  const search = page.getByRole('searchbox', { name: 'Address, city or ZIP' });
  await search.fill('14-8 Edge');
  await search.press('Enter');
  await page.getByRole('button', { name: 'Edge Ave, Test City' }).click();
  await page.getByRole('button', { name: /No exact match/ }).click();
  await expect(surface).toHaveAttribute('data-layer', 'areas');
  await expect(page.locator('.md-stats')).toContainText('Visible areas · 3');
  await page.locator('.md-surface').click();
  await expect(page.locator('.md-stats')).toContainText('In view · 1');
  expect(requests).toBe(1);
  await search.fill('14-7 Edge');
  await search.press('Enter');
  await page.getByRole('button', { name: 'Edge Ave, Test City' }).click();
  await expect(page.locator('.md-address')).toHaveText('14-7 Edge Ave, Test City');
  await page.getByRole('button', { name: 'Building list' }).click();
  await expect(page.getByRole('button', { name: /21 Edge Ave/ })).toBeVisible();
  expect(requests).toBe(2);
});
