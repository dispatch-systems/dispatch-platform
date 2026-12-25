import {
  test,
  expect,
  expectEverySize,
  atHome,
  login,
  openDsp,
} from '../../../../core/shell/tests/support/fixtures.js';
import type { MealComparisonPage } from '../../api/index.js';

// The server's day and the page's clock, in the DSP's Chicago: Tuesday at noon.
test.use({ dispatchOptions: { env: { DISPATCH_FIXTURE_TODAY: '2026-09-15' } } });

test('Late DAs on Home says none late only once Paycom shows it, follows the DSP’s late rule as it changes, and opens Meal Breaks on today’s late DAs', async ({
  page,
  dispatch,
}) => {
  const owner = await dispatch.client();
  const dsp = owner.session.dsps.find(
    (item: { name: string }) => item.name === 'Northline Logistics',
  );
  await owner.select(dsp.id);
  await page.clock.setFixedTime(new Date('2026-09-15T17:00:00Z'));
  // Paycom last read the night before, with Flex already in for today.
  let paycomCollectedAt = '2026-09-15T04:31:00Z';
  await page.route('**/api/dsp/paycom/meal-breaks/page?*', async (route) => {
    const response = await route.fetch();
    const day = (await response.json()) as MealComparisonPage;
    await route.fulfill({ json: { ...day, paycomCollectedAt } satisfies MealComparisonPage });
  });
  await login(page);
  await openDsp(page, dsp.name);
  await atHome(page);
  await page.getByRole('button', { name: 'Add widget', exact: true }).click();
  await page.getByRole('dialog').getByRole('button', { name: 'Late DAs', exact: true }).click();
  await page.getByRole('button', { name: 'Done', exact: true }).click();
  const widget = page.getByRole('article', { name: 'Late DAs' });
  await expect(widget).toContainText('No Paycom punches yet');
  // Today's demo DAs all punched in at 8:00, before the 10:01 they'd be late at: known only of a
  // reading after it.
  const none = widget.locator('.widget-zero');
  paycomCollectedAt = '2026-09-15T13:31:00Z';
  await page.reload();
  await expect(none).toHaveText('0 latePaycom 8:31 AM');
  await expect(none.locator('svg')).toHaveCount(0);
  paycomCollectedAt = '2026-09-15T16:02:00Z';
  await page.reload();
  await expect(none).toHaveText('0 latePaycom 11:02 AM');
  await expect(none.locator('svg')).toHaveCount(1);
  // The DSP moves its rule to 8:00: each of them is late now, here as on Meal Breaks.
  const { sections } = (await owner.get('/api/dsp/settings')).value;
  const rule = sections.find((section: { id: string }) => section.id === 'timecard.late_das');
  const saved = await owner.post('/api/dsp/settings/timecard.late_das', {
    values: { time: '08:00', departments: [] },
    revision: rule.revision,
  });
  expect(saved.status).toBe(200);
  await page.reload();
  const foot = widget.getByText(/^\d+ late · Paycom 11:02 AM$/);
  await expect(foot).toBeVisible();
  const late = (await foot.textContent())!.split(' ')[0];
  await expect(widget.getByRole('listitem').first()).toContainText('8:00 AM');
  await widget.getByRole('link').click();
  await expect(page.getByRole('tab', { name: 'Meal Breaks', exact: true })).toHaveAttribute(
    'aria-selected',
    'true',
  );
  await expect(page.getByRole('button', { name: `Late DAs ${late}`, exact: true })).toHaveAttribute(
    'aria-pressed',
    'true',
  );
  await expect(page.locator('.meal-table tbody > tr')).toHaveCount(Number(late));
  // Every size it declares holds them: a count, or a list of them.
  await expectEverySize(page, dsp.id, 'timecard.late_das', (grid) =>
    expect(grid.locator('.widget:not(:has(.widget-count, .widget-list))')).toHaveCount(0),
  );
});
