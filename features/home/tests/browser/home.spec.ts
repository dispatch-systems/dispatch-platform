import {
  test,
  expect,
  askingFirst,
  atHome,
  login,
  openDsp,
  placeWidgets,
} from '../../../../core/shell/tests/support/fixtures.js';

test('a member opens their DSP on its home page, blank until they add a widget, and still being built in a window as narrow as a drawer', async ({
  page,
}) => {
  await login(page, 'member@dispatch.test');
  await expect(page.getByRole('heading', { name: 'Home', exact: true, level: 1 })).toBeVisible();
  await expect(page.getByRole('button', { name: 'Add widget', exact: true })).toBeVisible();
  await expect(page.getByRole('link', { name: 'Home Page', exact: true })).toHaveAttribute(
    'aria-current',
    'page',
  );
  await page.setViewportSize({ width: 980, height: 900 });
  await expect(
    page.getByRole('heading', { name: 'Currently under development', exact: true }),
  ).toBeVisible();
  await expect(page.getByText('We’re building your DSP home page.', { exact: true })).toBeVisible();
});

test('a resize the pointer is taken from, as a menu takes it, is kept as the page shows it', async ({
  page,
  dispatch,
}) => {
  const owner = await dispatch.client();
  const dsp = owner.session.dsps.find(
    (item: { name: string }) => item.name === 'Northline Logistics',
  );
  await owner.select(dsp.id);
  // Sizes are read as they change, not while they glide.
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await login(page);
  await openDsp(page, dsp.name);
  await atHome(page);
  await page.getByRole('button', { name: 'Add widget', exact: true }).click();
  await page.getByRole('dialog').getByRole('button', { name: 'Late DAs', exact: true }).click();
  const widget = page.getByRole('article', { name: 'Late DAs' });
  const width = async () => (await widget.boundingBox())!.width;
  const added = (await widget.boundingBox())!;
  // Its right edge dragged its own width further, then a second button pressed: the menu that
  // opens takes the pointer as it next moves, and the release never reaches the edge.
  const [edge, middle] = [added.x + added.width, added.y + added.height / 2];
  await page.mouse.move(edge, middle);
  await page.mouse.down();
  await page.mouse.move(edge + added.width, middle, { steps: 4 });
  await page.mouse.down({ button: 'right' });
  await page.mouse.up({ button: 'right' });
  await page.mouse.move(edge + added.width + 30, middle, { steps: 3 });
  await page.mouse.up();
  await expect.poll(width).toBeGreaterThan(added.width * 1.5);
  const resized = await width();
  // What the page keeps is what it showed: the same size once the page is no longer arranged.
  await page.getByRole('button', { name: 'Done', exact: true }).click();
  await expect(page.getByRole('button', { name: 'Edit', exact: true })).toBeVisible();
  await expect.poll(async () => Math.abs((await width()) - resized)).toBeLessThan(2);
});

test("a widget's × in edit mode sits on its corner, clear of what its header says", async ({
  page,
  dispatch,
}) => {
  const owner = await dispatch.client();
  const dsp = owner.session.dsps.find(
    (item: { name: string }) => item.name === 'Northline Logistics',
  );
  // One cell, where its header's day reaches the corner.
  await placeWidgets(owner, dsp.id, [{ id: 'timecard.late_das', columns: 1, rows: 1 }]);
  await login(page);
  await openDsp(page, dsp.name);
  await atHome(page);
  await page.getByRole('button', { name: 'Edit', exact: true }).click();
  const widget = page.getByRole('article', { name: 'Late DAs' });
  const said = widget.locator('header > :is(strong, span)');
  await expect(said).toHaveCount(2);
  const remove = (await page.getByRole('button', { name: 'Remove Late DAs' }).boundingBox())!;
  for (const box of await Promise.all((await said.all()).map((part) => part.boundingBox()))) {
    const clear =
      remove.x >= box!.x + box!.width ||
      remove.x + remove.width <= box!.x ||
      remove.y >= box!.y + box!.height ||
      remove.y + remove.height <= box!.y;
    expect(clear, JSON.stringify({ remove, box })).toBe(true);
  }
});

test('Home never shows a widget at every size on Production, whatever its address asks', async ({
  page,
  dispatch,
}) => {
  const owner = await dispatch.client();
  const dsp = owner.session.dsps.find(
    (item: { name: string }) => item.name === 'Northline Logistics',
  );
  // The session the page reads says Production, as Production's server says it.
  await askingFirst(page);
  await page.route('**/api/session', async (route) => {
    const response = await route.fetch();
    const json = { ...(await response.json()), environment: 'production' };
    await route.fulfill({ response, json });
  });
  await login(page);
  await openDsp(page, dsp.name);
  await page.goto(`/#dsp/${dsp.id}/overview?sizes=timecard.late_das`);
  await page.reload();
  await expect(page.getByRole('heading', { name: 'Home', exact: true, level: 1 })).toBeVisible();
  await expect(page.getByRole('heading', { name: 'Late DAs', level: 1 })).toHaveCount(0);
});

test('Home in a window smaller than its grid shows all of it, scaled down, and never scrolls', async ({
  page,
  dispatch,
}) => {
  const owner = await dispatch.client();
  const dsp = owner.session.dsps.find(
    (item: { name: string }) => item.name === 'Northline Logistics',
  );
  // In the grid's bottom right corner, where a page too small for it would cut it off.
  await placeWidgets(owner, dsp.id, [{ id: 'dvic.latest', columns: 4, rows: 4, x: 8, y: 3 }]);
  await login(page);
  await openDsp(page, dsp.name);
  for (const size of [
    { width: 1366, height: 768 },
    { width: 1024, height: 768 },
  ]) {
    await page.setViewportSize(size);
    await atHome(page);
    for (const editing of [false, true]) {
      if (editing) await page.getByRole('button', { name: 'Edit', exact: true }).click();
      // Inside the window, once the page has taken its new size.
      const widget = page.getByRole('article', { name: 'Latest DVIC' });
      await expect
        .poll(async () => {
          const box = (await widget.boundingBox())!;
          return box.x + box.width <= size.width && box.y + box.height <= size.height;
        })
        .toBe(true);
      // Nothing past the page's edges, which would be cut off, as it never scrolls.
      const past = await page.evaluate(() =>
        [document.scrollingElement!, document.querySelector('.page-container')!].map((element) => [
          element.scrollWidth - element.clientWidth,
          element.scrollHeight - element.clientHeight,
        ]),
      );
      expect(past).toEqual([
        [0, 0],
        [0, 0],
      ]);
    }
    await page.getByRole('button', { name: 'Done', exact: true }).click();
  }
});

test('a widget moved or resized on a grid scaled down lands where the pointer let it go', async ({
  page,
  dispatch,
}) => {
  const owner = await dispatch.client();
  const dsp = owner.session.dsps.find(
    (item: { name: string }) => item.name === 'Northline Logistics',
  );
  await placeWidgets(owner, dsp.id, [{ id: 'timecard.late_das', columns: 2, rows: 2 }]);
  await page.setViewportSize({ width: 1024, height: 768 });
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await login(page);
  await openDsp(page, dsp.name);
  await atHome(page);
  await page.getByRole('button', { name: 'Edit', exact: true }).click();
  const widget = page.getByRole('article', { name: 'Late DAs' });
  const kept = async () => {
    const view = await owner.select(dsp.id);
    const [at] = view.preferences['home.layout'].value.widgets;
    return { x: at.x, w: at.w };
  };
  // Moved by its own width and the gap after it, as the window shows them, once the editor's grid
  // is drawn: two columns over.
  const gap = await page
    .locator('.home-board')
    .evaluate((board) => (16 * board.getBoundingClientRect().width) / board.clientWidth);
  const box = (await widget.boundingBox())!;
  const [x, y] = [box.x + box.width / 2, box.y + box.height / 2];
  await page.mouse.move(x, y);
  await page.mouse.down();
  await page.mouse.move(x + box.width + gap, y, { steps: 6 });
  await page.mouse.up();
  await expect.poll(kept).toEqual({ x: 2, w: 2 });
  // Its right edge dragged its own width further: twice as wide.
  const moved = (await widget.boundingBox())!;
  const [edge, middle] = [moved.x + moved.width, moved.y + moved.height / 2];
  await page.mouse.move(edge, middle);
  await page.mouse.down();
  await page.mouse.move(edge + moved.width + gap, middle, { steps: 6 });
  await page.mouse.up();
  await expect.poll(kept).toEqual({ x: 2, w: 4 });
});
