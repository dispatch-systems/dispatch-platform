import {
  test,
  expect,
  login,
  atHome,
  demo,
} from '../../../../core/shell/tests/support/fixtures.js';
import type { WorkDriver, WorkHours } from '../../api/index.js';

test('Work Hours edits a planned start and filters the same seven-day read', async ({ page }) => {
  const driver: WorkDriver = {
    id: 'Lee',
    name: 'Jordan Lee',
    assignment: 'working',
    shiftStart: 570,
    shiftEnd: 1050,
    days: [630, 605, 0, 650, 635, 630, 0],
    clockIn: null,
    clockOut: null,
    runningSince: null,
    deadline: null,
    issue: null,
  };
  let reads = 0;
  await page.route('**/api/dsp/timecards/work-hours?*', async (route) => {
    reads++;
    const hours: WorkHours = {
      date: new URL(route.request().url()).searchParams.get('date')!,
      collectedAt: null,
      scheduleAvailable: true,
      clockChanges: [],
      drivers: [
        {
          ...driver,
          id: 'Reed',
          name: 'Alex Reed',
          assignment: 'off',
          shiftStart: null,
          shiftEnd: null,
        },
        driver,
        { ...driver, id: 'Chan', name: 'Sam Chan', days: [600, 600, 600, 600, 600, 600, 0] },
      ],
    };
    await route.fulfill({ json: hours });
  });
  await login(page, demo.member);
  await atHome(page);
  if (page.viewportSize()!.width < 700)
    await page.getByRole('button', { name: 'Open navigation' }).click();
  await page.getByRole('link', { name: 'Timecard', exact: true }).click();
  await page.getByRole('tab', { name: 'Work Hours' }).click();
  const table = page.getByRole('table', { name: 'Rolling seven-day work hours' });
  await expect(table.locator('tbody tr').first()).toContainText('Sam Chan');
  await expect(table).not.toContainText('Alex Reed');
  await expect(table).toContainText('30m short');
  const initialReads = reads;
  await page.getByRole('button', { name: 'Jordan Lee planned clock-in' }).click();
  const editor = page.getByRole('dialog', { name: 'Jordan Lee planned clock-in' });
  await expect(editor).toBeInViewport({ ratio: 1 });
  await editor.getByRole('button', { name: '15 minutes later' }).click();
  await page.keyboard.press('Escape');
  const changes = page.getByRole('dialog', { name: 'Save changes?' });
  await changes.getByRole('button', { name: 'Discard changes' }).click();
  await expect(editor).toBeHidden();
  await page.getByRole('button', { name: 'Jordan Lee planned clock-in' }).click();
  await expect(editor.getByLabel('Clock-in time')).toHaveValue('09:30');
  await editor.getByLabel('Clock-in time').fill('10:00');
  await expect(editor).toContainText('5:30 PM');
  await editor.getByRole('button', { name: 'Set time' }).click();
  await expect(table).toContainText('5:30 PM');
  await expect(table).not.toContainText('At risk');
  const group = page.getByRole('button', { name: 'Planned clock-in', exact: true });
  await group.click();
  const plan = page.getByRole('dialog', { name: 'Planned clock-in', exact: true });
  await plan.getByLabel('Clock-in time').fill('10:15');
  await plan.getByRole('button', { name: 'Close' }).click();
  await changes.getByRole('button', { name: 'Save changes' }).click();
  await expect(group).toContainText('10:15 AM');
  await page.getByRole('button', { name: 'Jordan Lee', exact: true }).click();
  await expect(table).toContainText('Prior 6 days');
  await page.getByRole('button', { name: 'All drivers' }).click();
  await expect(table).toContainText('Alex Reed');
  const alex = page.getByRole('button', { name: 'Alex Reed planned clock-in' });
  await alex.click();
  await page.getByLabel('Clock-in time').fill('08:45');
  await page.getByRole('button', { name: 'Scheduled today' }).press('Enter');
  await expect(table).toContainText('Alex Reed');
  await changes.getByRole('button', { name: 'Save changes' }).click();
  await expect(table).not.toContainText('Alex Reed');
  await page.getByRole('button', { name: 'All drivers' }).click();
  await expect(alex).toContainText('8:45 AM');
  await page.getByRole('button', { name: 'Search drivers' }).click();
  await page.getByRole('searchbox', { name: 'Driver name' }).fill('Reed');
  await expect(table).not.toContainText('Jordan Lee');
  expect(reads).toBe(initialReads);

  await group.click();
  await plan.getByLabel('Clock-in time').fill('10:30');
  const daily = page.getByRole('tab', { name: 'Timecard', exact: true });
  await daily.press('Enter');
  await changes.getByRole('button', { name: 'Discard changes' }).click();
  await expect(daily).toHaveAttribute('aria-selected', 'true');
});
