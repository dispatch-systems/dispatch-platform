import {
  assessMealResponse,
  mealPageFixture,
  type MealComparisonSource,
} from '../support/assessment.js';
import type { Page } from '@playwright/test';
import {
  test,
  expect,
  demo,
  login,
  openDsp,
  atHome,
} from '../../../../core/shell/tests/support/fixtures.js';
import { expectDate, setDate } from '../support/page.js';
import type {
  DailySyncStatus,
  EmployeeSyncSource,
  EmployeeSyncStatus,
  MealSource,
} from '../../api/index.js';
import type { Job } from '../../../../core/collection/api/index.js';
import type { AuditPage } from '../../../../core/platform_owner/api/index.js';
import { paycomDefaults } from '../../frontend/paycom.js';
import { syncJob, type SyncStarted } from '../support/status.js';

const date = '2026-09-15';
const paycomUrl = (code: string) =>
  `https://www.paycomonline.net/v4/cl/web.php/timecard/index?firstrefno=${code}&perioddates=2026-09-06_2026-09-19&formtype=SUMMARY`;
const cortexUrl = (route: string) =>
  `https://logistics.amazon.com/operations/execution/itineraries/${route}/documentType/Itinerary?selectedDay=${date}`;
const stopUrl = (route: string, stop: number) => `${cortexUrl(route)}&selectedStopId=${stop}`;
function sample(): MealComparisonSource {
  const instant = (clock: string) => new Date(`${date}T${clock}:00-07:00`).toISOString();
  const employee = (
    id: number,
    name: string,
    punches: string[] | null,
    meal: string[] | null,
  ): MealSource => ({
    id: `paycom:E00${id}`,
    name,
    paycom: punches
      ? {
          employeeCode: `E00${id}`,
          name,
          status: 'Complete',
          punches:
            punches.length === 2
              ? [{ in: punches[0]!, out: punches[1]!, hours: null }]
              : [
                  { in: punches[0]!, out: punches[1]!, hours: null },
                  { in: punches[2]!, out: punches[3]!, hours: null },
                ],
          sourceUrl: paycomUrl(`E00${id}`),
        }
      : null,
    cortexUnreadable: [],
    cortex: meal
      ? [
          {
            cortexId: `driver-${id}`,
            driverName: name,
            itineraryId: `route-${id}`,
            mealId: `meal-${id}`,
            station: 'DEMO1',
            timezone: 'America/Los_Angeles',
            collectedAt: '2026-09-16T06:00:00Z',
            lastDelivery: instant(meal[0]!),
            start: instant(meal[1]!),
            end: instant(meal[2]!),
            firstDelivery: instant(meal[3]!),
            beforeStatus: 'verified',
            afterStatus: 'verified',
            sourceUrl: cortexUrl(`route-${id}`),
            // Casey's meal was published before delivery stops were read.
            ...(id === 5
              ? {}
              : {
                  lastDeliveryUrl: stopUrl(`route-${id}`, 2 * id),
                  firstDeliveryUrl: stopUrl(`route-${id}`, 2 * id + 1),
                }),
          },
        ]
      : [],
  });
  const rows = [
    employee(
      1,
      'Alex Morgan',
      ['09:42', '14:34', '15:04', '19:08'],
      ['14:33', '14:38', '15:08', '15:10'],
    ),
    employee(
      2,
      'Jordan Lee',
      ['09:50', '13:40', '14:10', '18:44'],
      ['13:38', '13:40', '14:10', '14:12'],
    ),
    employee(3, 'Taylor Reed', ['09:46', '18:52'], ['14:15', '14:18', '14:48', '14:51']),
    employee(4, 'Sam Patel', ['10:01', '14:20', '14:50', '19:02'], null),
    employee(5, 'Casey Brooks', null, ['14:10', '14:12', '14:42', '14:44']),
  ];
  return {
    date,
    timezone: 'America/Los_Angeles',
    rows,
    paycomCollectedAt: '2026-09-16T06:00:00Z',
    cortexPublications: [
      { station: 'DEMO1', timezone: 'America/Los_Angeles', collectedAt: '2026-09-16T06:00:00Z' },
    ],
    drivers: rows.flatMap((r, i) =>
      r.cortex.map((m) => ({
        id: m.cortexId,
        name: m.driverName,
        paycomCode: `E00${i + 1}`,
      })),
    ),
  };
}
async function open(page: Page, member = false, selectedDate: string | null = date) {
  await login(page, member ? demo.member : demo.email);
  if (!member) await openDsp(page, 'Northline Logistics');
  await atHome(page);
  if (page.viewportSize()!.width < 700)
    await page.getByRole('button', { name: 'Open navigation' }).click();
  await page.getByRole('link', { name: 'Timecard', exact: true }).click();
  await page.getByRole('tab', { name: 'Meal Breaks', exact: true }).click();
  if (selectedDate) await setDate(page, selectedDate);
}
async function mockComparison(page: Page, data = sample, unavailableDate?: string) {
  const errors: string[] = [];
  page.on('pageerror', (error) => errors.push(error.message));
  await page.route('**/api/dsp/paycom/settings', (route) =>
    route.fulfill({ json: paycomDefaults }),
  );
  await page.route('**/api/dsp/paycom/meal-breaks/page?*', async (route) => {
    const selected = new URL(route.request().url()).searchParams.get('date');
    if (selected === unavailableDate)
      return route.fulfill({
        status: 503,
        json: { error: 'platform_busy', message: 'Please try again.' },
      });
    await route.fulfill({
      json: mealPageFixture({ ...data(), date: selected }, route.request().url()),
    });
  });
  return errors;
}

test('comparison filters, search and details use the assessed meal data', async ({ page }) => {
  const errors = await mockComparison(page);
  await page.route('**/api/dsp/paycom/meal-breaks/period?*', async (route) => {
    const response = await route.fetch();
    const data = await response.json();
    if (new URL(route.request().url()).searchParams.get('source') === 'paycom:E001') {
      const source = sample();
      const row = source.rows[0]!;
      const instant = (clock: string) => new Date(`${date}T${clock}:00-07:00`).toISOString();
      row.cortex.push({
        ...row.cortex[0]!,
        mealId: 'later-meal',
        lastDelivery: instant('16:58'),
        start: instant('17:00'),
        end: instant('17:30'),
        firstDelivery: instant('17:32'),
      });
      const comparison = assessMealResponse({ ...source, rows: [row] });
      data.days = data.days.map((day: { date: string }) => (day.date === date ? comparison : day));
    }
    await route.fulfill({ response, json: data });
  });
  await page.setViewportSize({ width: 1586, height: 992 });
  await page.evaluate(() => window.scrollTo(0, 0));
  await open(page);
  await expect(page.getByRole('tablist', { name: 'Timecard' }).getByRole('tab')).toHaveText([
    'Timecard',
    'Work Hours',
    'Meal Breaks',
    'Employees',
  ]);
  await expect(page.getByRole('heading', { name: 'Meal Breaks', exact: true })).toBeVisible();
  await expect(page.locator('.meal-table tbody > tr')).toHaveCount(5);
  await expect(page.getByRole('button', { name: 'Gaps > 5 min 0', exact: true })).not.toHaveClass(
    /meal-gap-filter/,
  );
  await page.getByLabel('About meal break data').click();
  await expect(page.getByText('Delivery gaps use Flex only:', { exact: false })).toBeVisible();
  await page.getByLabel('About meal break data').click();
  await expect(page.getByRole('button', { name: 'Different times 1', exact: true })).toBeVisible();
  await expect(page.getByRole('button', { name: 'Missing data 3', exact: true })).toBeVisible();
  await expect(page.getByRole('row').filter({ hasText: 'Alex Morgan' })).toContainText('+4m');
  await page.getByRole('button', { name: 'Late DAs 1', exact: true }).click();
  await expect(page.locator('.meal-table tbody > tr')).toHaveCount(1);
  await expect(page.locator('.meal-table tbody > tr')).toContainText('Sam Patel');
  await page.getByRole('button', { name: 'Different times 1', exact: true }).click();
  await expect(page.locator('.meal-table tbody > tr')).toHaveCount(1);
  await page.getByRole('button', { name: 'Missing data 3', exact: true }).click();
  await expect(page.locator('.meal-table tbody > tr')).toHaveCount(3);
  await page.getByRole('button', { name: 'All 5', exact: true }).click();
  await page.getByLabel('Search meal break employees').fill('Alex');
  // The search filters a deferred render later.
  await expect(page.locator('.meal-table tbody > tr')).toHaveCount(1);
  await page.getByRole('button', { name: 'Details for Alex Morgan', exact: true }).click();
  await expect(page.locator('.meal-detail').getByLabel('Meal break gap summary')).toBeVisible();
  await expect(page.locator('.meal-detail')).toContainText('Total time beyond 5 min');
  await expect(page.locator('.meal-detail')).not.toContainText('Paycom punches');
  await page.getByRole('button', { name: 'Alex Morgan', exact: true }).click();
  await expect(page.getByRole('tab', { name: 'Employees', exact: true })).toHaveAttribute(
    'aria-selected',
    'true',
  );
  await expect(page.locator('.employee-identity h3')).toHaveText('Avery Morgan');
  const view = page.getByRole('group', { name: 'Employee view', exact: true });
  await expect(view.getByRole('button', { name: 'Meal Breaks', exact: true })).toHaveAttribute(
    'aria-pressed',
    'true',
  );
  await expect(page.locator('.employee-meals .meal-table tbody > tr')).toHaveCount(15);
  const employeeMeals = page.getByRole('table', { name: 'Employee meal breaks' });
  await expect(employeeMeals.getByRole('button', { name: /^Details for / })).toHaveCount(0);
  const laterMeal = employeeMeals.getByRole('row').filter({ hasText: 'Meal 2' });
  await expect(laterMeal).toBeVisible();
  await expect(laterMeal).toContainText('5:00 PM');
  await expect(laterMeal).toContainText('5:30 PM');
  const period = await page.locator('.employee-period-controls > span').textContent();
  await view.getByRole('button', { name: 'Timecard', exact: true }).click();
  await expect(page.getByRole('table', { name: 'Employee timecard' })).toBeVisible();
  await expect(page.locator('.employee-period-controls > span')).toHaveText(period!);
  await view.getByRole('button', { name: 'Meal Breaks', exact: true }).click();
  await page.locator('.employees-person').filter({ hasText: 'Jordan Ellis' }).click();
  await expect(view.getByRole('button', { name: 'Meal Breaks', exact: true })).toHaveAttribute(
    'aria-pressed',
    'true',
  );
  await expect(page.locator('.employee-meals .meal-table tbody > tr')).toHaveCount(14);
  expect(errors).toEqual([]);
});

test('refreshing unmatched drivers offers the Driver Match review and returns to meals', async ({
  page,
}) => {
  let data = sample();
  const errors = await mockComparison(page, () => data);
  await open(page);
  await expect(page.locator('.meal-link-notice')).toHaveCount(0);
  // A driver Driver Match has not matched appears alone, with the way to review them.
  data = {
    ...data,
    drivers: data.drivers.map((d) => (d.id === 'driver-5' ? { ...d, paycomCode: null } : d)),
  };
  await page.getByRole('button', { name: 'Refresh meal breaks', exact: true }).click();
  await expect(
    page.getByText('1 Flex driver is not matched to a Paycom employee', { exact: false }),
  ).toBeVisible();
  await page.getByRole('button', { name: 'Review in Driver Match', exact: true }).click();
  await expect(page).toHaveURL(/\/driver-match$/);
  // Driver Match is a page of Settings, whose sidebar shows beside it.
  const settings = page.getByRole('navigation', { name: 'Settings', exact: true });
  await expect(settings.getByRole('link', { name: /^Driver Match/ })).toHaveAttribute(
    'aria-current',
    'page',
  );
  await page.getByRole('complementary').getByRole('button', { name: 'Back', exact: true }).click();
  // Settings lists a Timecard of its own until its sidebar has gone.
  await expect(settings).toHaveCount(0);
  await page.getByRole('link', { name: 'Timecard', exact: true }).click();
  await page.getByRole('tab', { name: 'Meal Breaks', exact: true }).click();
  await setDate(page, date);
  await expect(page.locator('.meal-table tbody > tr')).toHaveCount(5);
  expect(errors).toEqual([]);
});

test('an unavailable day clears the previous table and the next day recovers it', async ({
  page,
}) => {
  const errors = await mockComparison(page, sample, '2026-09-14');
  await open(page);
  await expect(page.locator('.meal-table tbody > tr')).toHaveCount(5);
  await page.getByRole('button', { name: 'Previous day', exact: true }).click();
  await expect(page.getByRole('button', { name: 'Previous day', exact: true })).toBeFocused();
  await expect(page.getByRole('alert')).toBeVisible();
  await expect(page.locator('.meal-table')).toHaveCount(0);
  await page.getByRole('button', { name: 'Next day', exact: true }).click();
  await expect(page.locator('.meal-table tbody > tr')).toHaveCount(5);
  expect(errors).toEqual([]);
});

test('Flex gap badges and employee filter preserve comparison statuses and expose later meals', async ({
  page,
}) => {
  const data = sample();
  const instant = (clock: string) => new Date(`${date}T${clock}-07:00`).toISOString();
  Object.assign(data.rows[1]!.cortex[0]!, {
    lastDelivery: instant('13:31:00'),
    firstDelivery: instant('14:16:00'),
  });
  Object.assign(data.rows[2]!.cortex[0]!, {
    lastDelivery: instant('14:11:59'),
    firstDelivery: instant('14:53:00'),
  });
  data.rows[4]!.cortex.push({
    ...data.rows[4]!.cortex[0]!,
    mealId: 'second-meal',
    lastDelivery: instant('16:52:00'),
    start: instant('17:00:00'),
    end: instant('17:30:00'),
    firstDelivery: instant('17:37:00'),
  });
  await mockComparison(page, () => data);
  await page.setViewportSize({ width: 1586, height: 992 });
  await page.evaluate(() => window.scrollTo(0, 0));
  await open(page, true);
  const jordan = page.getByRole('row').filter({ hasText: 'Jordan Lee' });
  const alex = page.getByRole('row').filter({ hasText: 'Alex Morgan' });
  const taylor = page.getByRole('row').filter({ hasText: 'Taylor Reed' });
  await expect(jordan.locator('.meal-gap.over-limit')).toHaveText([
    '9m before lunch',
    '6m after lunch',
  ]);
  await expect(jordan.locator('.meal-status')).toHaveText('Same times');
  // A gap over 5 minutes opens the stop of its delivery, like the time above it, with no
  // tooltip on hover.
  const before = jordan.getByRole('link', {
    name: 'Last delivery → Flex OUT LUNCH: 9m · over 5 minutes (open stop in Cortex)',
    exact: true,
  });
  const after = jordan.getByRole('link', {
    name: 'Flex IN LUNCH → first delivery: 6m · over 5 minutes (open stop in Cortex)',
    exact: true,
  });
  await expect(before).toHaveAttribute('href', stopUrl('route-2', 4));
  await expect(after).toHaveAttribute('href', stopUrl('route-2', 5));
  for (const link of [before, after]) {
    await expect(link).toHaveAttribute('target', '_blank');
    await expect(link).toHaveAttribute('rel', 'noreferrer');
  }
  await expect(alex.locator('.meal-gap.over-limit')).toHaveCount(0);
  await expect(taylor.locator('.meal-gap.over-limit')).toHaveCount(1);
  await expect(page.getByRole('button', { name: 'Gaps > 5 min 3', exact: true })).toBeVisible();
  await expect(page.getByRole('columnheader')).toHaveCount(8);
  await page.emulateMedia({ colorScheme: 'dark' });
  await page.getByRole('button', { name: 'Gaps > 5 min 3', exact: true }).click();
  await expect(page.locator('.meal-table tbody > tr')).toHaveCount(3);
  await expect(page.getByRole('row').filter({ hasText: 'Casey Brooks' })).toContainText(
    'Gap over 5m on another meal',
  );
  await page.getByRole('button', { name: 'Details for Casey Brooks', exact: true }).click();
  await expect(page.locator('.meal-extra .meal-gap.over-limit')).toHaveText([
    '8m before lunch',
    '7m after lunch',
  ]);
  // Nothing on the tab, open details included, shows a tooltip on hover.
  await expect(page.locator('.meal-page [title]')).toHaveCount(0);
  await page.getByLabel('Search meal break employees').fill('Jordan');
  await expect(page.locator('.meal-table tbody > tr')).toHaveCount(1);
  data.rows[1]!.cortex[0]!.firstDelivery = null;
  data.rows[1]!.cortex[0]!.afterStatus = 'unavailable';
  await page.getByRole('button', { name: 'Refresh meal breaks', exact: true }).click();
  await expect(jordan.locator('.meal-gap').last()).toHaveText('Gap unavailable');
  await expect(jordan.locator('.meal-gap.over-limit')).toHaveCount(1);
  await expect(page.getByRole('button', { name: 'Gaps > 5 min 3', exact: true })).toHaveAttribute(
    'aria-pressed',
    'true',
  );
  await expect(page.getByLabel('Search meal break employees')).toHaveValue('Jordan');
  await page.getByLabel('Search meal break employees').fill('');
  await page.setViewportSize({ width: 390, height: 844 });
  await expect(page.getByRole('button', { name: 'Gaps > 5 min 3', exact: true })).toBeVisible();
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
});
test('each time opens the Paycom timecard, Cortex route or delivery stop it was read from', async ({
  page,
}) => {
  const data = sample();
  const instant = (clock: string) => new Date(`${date}T${clock}:00-07:00`).toISOString();
  // A second meal on another route links to that route; its row has no IN or OUT DAY. Its
  // last delivery's stop was not read, so that one opens the route.
  data.rows[0]!.cortex.push({
    ...data.rows[0]!.cortex[0]!,
    itineraryId: 'route-1b',
    mealId: 'second-meal',
    lastDelivery: instant('16:52'),
    start: instant('17:00'),
    end: instant('17:30'),
    firstDelivery: instant('17:37'),
    sourceUrl: cortexUrl('route-1b'),
    lastDeliveryUrl: null,
    firstDeliveryUrl: stopUrl('route-1b', 7),
  });
  await mockComparison(page, () => data);
  await open(page, true);
  const links = (name: string, extra = false) =>
    page
      .locator(extra ? '.meal-extra' : '.meal-table tbody > tr:not(.meal-extra)')
      .filter(extra ? {} : { hasText: name })
      .getByRole('link');
  const hrefs = (name: string, extra = false) =>
    links(name, extra).evaluateAll((all) => all.map((a) => a.getAttribute('href')));
  const paycom = paycomUrl('E001');
  const cortex = cortexUrl('route-1');
  // IN DAY, last delivery, OUT LUNCH Paycom and Flex, IN LUNCH Paycom and Flex, first
  // delivery, OUT DAY. Each delivery opens the route at its stop.
  expect(await hrefs('Alex Morgan')).toEqual([
    paycom,
    stopUrl('route-1', 2),
    paycom,
    cortex,
    paycom,
    cortex,
    stopUrl('route-1', 3),
    paycom,
  ]);
  await expect(
    page.getByRole('link', { name: '9:42 AM (open timecard in Paycom)', exact: true }),
  ).toHaveAttribute('href', paycom);
  await expect(
    page.getByRole('link', { name: '2:33 PM (open stop in Cortex)', exact: true }),
  ).toHaveAttribute('href', stopUrl('route-1', 2));
  for (const link of await links('Alex Morgan').all()) {
    await expect(link).toHaveAttribute('target', '_blank');
    await expect(link).toHaveAttribute('rel', 'noreferrer');
  }
  await page.getByRole('button', { name: 'Details for Alex Morgan', exact: true }).click();
  // Its Paycom lunch is missing, so those two still open the timecard. Both its gaps are
  // over 5 minutes, so each also opens what its delivery time does.
  expect(await hrefs('', true)).toEqual([
    cortexUrl('route-1b'),
    cortexUrl('route-1b'),
    paycom,
    cortexUrl('route-1b'),
    paycom,
    cortexUrl('route-1b'),
    stopUrl('route-1b', 7),
    stopUrl('route-1b', 7),
  ]);
  // Taylor's Paycom day has no lunch punches: the missing times still open the timecard.
  await expect(
    page
      .getByRole('row')
      .filter({ hasText: 'Taylor Reed' })
      .getByRole('link', { name: /^Not available \(open timecard in Paycom\)$/ }),
  ).toHaveCount(2);
  // Paycom only: no Flex links. Flex only: no Paycom links, and Casey's deliveries, read
  // before their stops were, open the route.
  expect(await hrefs('Sam Patel')).toEqual(Array(4).fill(paycomUrl('E004')));
  expect(await hrefs('Casey Brooks')).toEqual(Array(4).fill(cortexUrl('route-5')));
});
test('members can open real collected punch data without management controls', async ({ page }) => {
  await open(page, true);
  await page.getByRole('button', { name: 'Today', exact: true }).click();
  await expect(page.locator('.meal-table tbody > tr')).toHaveCount(12);
  await expect(page.getByRole('button', { name: 'Review in Driver Match' })).toHaveCount(0);
  await expect(
    page.getByText('Flex has no collection for this date.', { exact: false }),
  ).toBeVisible();
});

test('sync remains locked across dates, tabs and reloads until both sources stop', async ({
  page,
}) => {
  let paycomStatus: Job['status'] = 'succeeded';
  let flexStatus: Job['status'] = 'succeeded';
  let jobDate: string | null = null;
  const submitted: string[] = [];
  const errors: string[] = [];
  page.on('pageerror', (error) => errors.push(error.message));
  let holdStatus: Promise<void> | undefined;
  let releaseStatus!: () => void;
  const active = (status: string) => ['queued', 'running', 'waiting_verification'].includes(status);
  await page.route('**/api/dsp/jobs/meal-breaks?*', async (route) => {
    await holdStatus;
    const source = (status: Job['status'], kind: Job['kind']) => ({
      enabled: true,
      active: active(status),
      job: syncJob(status, kind),
      jobDate,
      collectedAt: null,
    });
    await route.fulfill({
      json: {
        date: new URL(route.request().url()).searchParams.get('date')!,
        scopeAvailable: true,
        paycom: source(paycomStatus, 'paycom.collect'),
        flex: source(flexStatus, 'cortex.meal_breaks.collect'),
      } satisfies DailySyncStatus,
    });
  });
  await page.route('**/api/dsp/jobs/employees?*', async (route) => {
    await holdStatus;
    const query = new URL(route.request().url()).searchParams;
    const source: EmployeeSyncSource = {
      enabled: true,
      active: false,
      total: 0,
      completed: 0,
      failed: 0,
      cancelled: 0,
      progress: 0,
      jobs: [],
    };
    await route.fulfill({
      json: {
        period: { from: query.get('from')!, to: query.get('to')! },
        through: query.get('to')!,
        requestId: null,
        scopeAvailable: true,
        active: active(paycomStatus) || active(flexStatus),
        complete: false,
        paycom: source,
        cortex: source,
      } satisfies EmployeeSyncStatus,
    });
  });
  await page.route('**/api/dsp/jobs/meal-breaks', async (route) => {
    jobDate = route.request().postDataJSON().date;
    submitted.push(jobDate!);
    paycomStatus = flexStatus = 'queued';
    holdStatus = new Promise((resolve) => {
      releaseStatus = resolve;
    });
    await route.fulfill({ status: 202, json: { date: jobDate!, jobs: [] } satisfies SyncStarted });
  });
  await page.route('**/api/dsp/paycom/meal-breaks/page?*', (route) =>
    route.fulfill({
      json: mealPageFixture(
        {
          ...sample(),
          date: new URL(route.request().url()).searchParams.get('date'),
        },
        route.request().url(),
      ),
    }),
  );
  await open(page, false, '2026-09-16');
  // The sign-in screen intentionally receives 401 from its initial session check.
  page.on('console', (message) => {
    if (message.type() === 'error') errors.push(message.text());
  });
  await expect(page).toHaveTitle(/Dispatch/);
  await expect(page).toHaveURL(/\/paycom/);
  await expect(page.getByRole('heading', { name: 'Meal Breaks', exact: true })).toBeVisible();
  await expect(page.locator('vite-error-overlay')).toHaveCount(0);
  const sync = page.getByRole('button', { name: 'Sync now', exact: true });
  const flex = page.getByRole('status', { name: 'Flex sync', exact: true });
  const periodFlex = page.getByRole('status', { name: 'Flex period sync', exact: true });
  const meals = page.getByRole('tab', { name: 'Meal Breaks', exact: true });
  const employees = page.getByRole('tab', { name: 'Employees', exact: true });
  await expect(sync).toBeEnabled();
  await sync.click();
  await expect(sync).toBeDisabled();
  // A completed POST must not unlock the Employees tab before fresh status arrives.
  await employees.click();
  await expect(sync).toBeDisabled();
  await expect.poll(() => submitted).toEqual(['2026-09-16']);
  releaseStatus();
  await expect(periodFlex).toHaveText('Flex · Ready');
  await expect(sync).toBeDisabled();
  await meals.click();
  await expect(flex).toHaveText('Flex queued · Sep 16');
  paycomStatus = 'succeeded';
  flexStatus = 'running';
  await page.reload();
  await employees.click();
  await expect(periodFlex).toHaveText('Flex · Ready');
  await expect(sync).toBeDisabled();
  await meals.click();
  await expect(flex).toHaveText('Flex running · Sep 16');
  await setDate(page, '2026-09-15');
  await expect(flex).toHaveText('Flex running · Sep 16');
  await expect(sync).toBeDisabled();
  await page.getByRole('tab', { name: 'Timecard', exact: true }).click();
  await expect(sync).toBeDisabled();
  await page.getByRole('link', { name: 'Home Page', exact: true }).click();
  await page.getByRole('link', { name: 'Timecard', exact: true }).click();
  await expectDate(page, '2026-09-15');
  await expect(sync).toBeDisabled();
  await expect(flex).toHaveText('Flex running · Sep 16');
  await meals.click();
  for (const width of [1440, 390]) {
    await page.setViewportSize({ width, height: 1000 });
    await expect(flex).toHaveText('Flex running · Sep 16');
    await expect(sync).toBeDisabled();
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(
      true,
    );
  }
  flexStatus = 'waiting_verification';
  await page.reload();
  await expect(flex).toHaveText('Flex waiting verification · Sep 16');
  await expect(sync).toBeDisabled();
  for (const terminal of ['succeeded', 'failed', 'cancelled'] as const) {
    flexStatus = terminal;
    await page.reload();
    await expect(sync).toBeEnabled();
  }
  expect(submitted).toEqual(['2026-09-16']);
  await sync.click();
  await expect.poll(() => submitted).toEqual(['2026-09-16', '2026-09-15']);
  await expect(sync).toBeDisabled();
  releaseStatus();
  expect(errors).toEqual([]);
});
test('shared date and sync controls survive tabs, navigation, reload and collection', async ({
  page,
}) => {
  await page.clock.install();
  let syncStatus: Job['status'] = 'succeeded';
  let flexStatus: Job['status'] = 'failed';
  let collectedAt = '2026-09-16T06:00:00Z';
  let syncRequests = 0;
  let mealReads = 0;
  const errors: string[] = [];
  page.on('pageerror', (error) => errors.push(error.message));
  await page.route('**/api/dsp/paycom/settings', (route) =>
    route.fulfill({ json: paycomDefaults }),
  );
  await page.route('**/api/dsp/paycom/status', async (route) => {
    // The reload below drops a status still being read, and with it its response; the
    // reloaded page asks for the status again.
    const response = await route.fetch().catch(() => null);
    const body = await response?.json().catch(() => null);
    if (!response || !body) return;
    body.connection.enabled = true;
    body.connection.status = 'ready';
    body.workforce.collectedAt = collectedAt;
    await route.fulfill({ response, json: body });
  });
  await page.route('**/api/dsp/paycom/meal-breaks/page?*', (route) => {
    mealReads++;
    const selected = new URL(route.request().url()).searchParams.get('date')!;
    const comparison = sample();
    return route.fulfill({
      json: mealPageFixture(
        {
          ...comparison,
          date: selected,
          paycomCollectedAt: collectedAt,
          rows: comparison.rows.map((row) => ({ ...row, name: `${row.name} ${selected}` })),
        },
        route.request().url(),
      ),
    });
  });
  await page.route('**/api/dsp/jobs/meal-breaks?*', (route) =>
    route.fulfill({
      json: {
        date: new URL(route.request().url()).searchParams.get('date')!,
        scopeAvailable: true,
        paycom: {
          enabled: true,
          active: syncStatus === 'queued',
          job: syncJob(syncStatus, 'paycom.collect'),
          jobDate: null,
          collectedAt,
        },
        flex: {
          enabled: true,
          active: flexStatus === 'queued',
          job: syncJob(flexStatus, 'cortex.meal_breaks.collect'),
          jobDate: null,
          collectedAt,
        },
      } satisfies DailySyncStatus,
    }),
  );
  await page.route('**/api/dsp/jobs/meal-breaks', (route) => {
    expect(route.request().method()).toBe('POST');
    expect(route.request().postDataJSON().requestId).toBeTruthy();
    expect(route.request().postDataJSON().date).toBe(date);
    syncRequests++;
    syncStatus = flexStatus = 'queued';
    return route.fulfill({ status: 202, json: { date, jobs: [] } satisfies SyncStarted });
  });
  await open(page);
  const sync = page.getByRole('button', { name: 'Sync now', exact: true });
  const timecards = page.getByRole('tab', { name: 'Timecard', exact: true });
  const meals = page.getByRole('tab', { name: 'Meal Breaks', exact: true });
  await timecards.click();
  await page.getByRole('button', { name: 'Previous day', exact: true }).click();
  await expect(page.getByRole('button', { name: 'Previous day', exact: true })).toBeFocused();
  await setDate(page, '2026-09-14');
  await setDate(page, date);
  for (const viewport of [
    { width: 1586, height: 992 },
    { width: 390, height: 844 },
  ]) {
    await page.setViewportSize(viewport);
    await timecards.click();
    await expectDate(page, date);
    await expectDate(page.locator('.paycom-timecard-heading'), date);
    await expect(
      page.locator('.page-heading').getByRole('button', { name: 'Sync now', exact: true }),
    ).toBeVisible();
    await expect(page.locator('.paycom-timecard-footer')).toContainText('America/Chicago');
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(
      true,
    );
    await meals.click();
    await expect(page.locator('.meal-table tbody > tr')).toHaveCount(5);
    await expectDate(page, date);
    // Neighboring dates may preload; every displayed row must belong to the selected date.
    await expect(page.locator('.meal-table tbody > tr').filter({ hasText: date })).toHaveCount(5);
    await expectDate(page.locator('.meal-heading'), date);
    await expect(
      page.locator('.page-heading').getByRole('button', { name: 'Sync now', exact: true }),
    ).toBeVisible();
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(
      true,
    );
  }
  await page.setViewportSize({ width: 1586, height: 992 });
  await page.evaluate(() => window.scrollTo(0, 0));
  await expect(page.getByRole('status', { name: 'Paycom sync', exact: true })).toContainText(
    'Paycom synced',
  );
  await expect(page.getByRole('status', { name: 'Flex sync', exact: true })).toHaveText(
    'Flex failed· Sep 16, 1:00 AM',
  );
  const before = mealReads;
  await sync.click();
  await expect(page.getByRole('status', { name: 'Paycom sync', exact: true })).toContainText(
    'queued',
  );
  await expect(sync).toBeDisabled();
  await expect(page.getByRole('status', { name: 'Flex sync', exact: true })).toContainText(
    'queued',
  );
  syncStatus = 'succeeded';
  collectedAt = '2026-09-16T06:05:00Z';
  await page.clock.fastForward(5000);
  await expect(page.getByRole('status', { name: 'Paycom sync', exact: true })).toContainText(
    'Paycom synced',
    { timeout: 10000 },
  );
  await expect(sync).toBeDisabled();
  await timecards.click();
  await expect(sync).toBeDisabled();
  await expect(page.getByRole('status', { name: 'Flex sync', exact: true })).toContainText(
    'queued',
  );
  flexStatus = 'failed';
  await meals.click();
  await page.clock.fastForward(5000);
  await expect.poll(() => mealReads, { timeout: 10000 }).toBeGreaterThan(before);
  await expect(sync).toBeEnabled({ timeout: 10000 });
  await expectDate(page, date);
  expect(syncRequests).toBe(1);
  await timecards.click();
  await sync.click();
  await expect(sync).toBeDisabled();
  // The button disables before its request reaches the route, and the route resets the
  // status below, so wait for exactly the second request before moving on.
  await expect.poll(() => syncRequests).toBe(2);
  syncStatus = flexStatus = 'succeeded';
  await page.getByRole('tab', { name: 'Employees', exact: true }).click();
  await meals.click();
  await expectDate(page, date);
  await page.getByRole('link', { name: 'Home Page', exact: true }).click();
  await page.getByRole('link', { name: 'Timecard', exact: true }).click();
  await expectDate(page, date);
  await page.reload();
  await expectDate(page, date);
  await meals.click();
  await page.getByRole('button', { name: 'Previous day', exact: true }).click();
  await timecards.click();
  await expectDate(page, '2026-09-14');
  await page.getByRole('button', { name: 'Exit view', exact: true }).click();
  await openDsp(page, 'Summit Delivery');
  await page.getByRole('link', { name: 'Timecard', exact: true }).click();
  // Another DSP starts on its own day, not the one chosen for the last DSP.
  await expect(page.getByLabel('Paycom date')).toBeVisible();
  await expect(page.getByLabel('Paycom date')).not.toHaveValue('09/14/2026');
  expect(errors).toEqual([]);
});

test.describe('DSP calendar dates', () => {
  // A manager in another state works on the DSP's business day (America/Chicago
  // for the seeded DSP), not their device's.
  test.use({ timezoneId: 'America/New_York' });
  test.beforeEach(async ({ page }) => {
    await page.route('**/api/dsp/paycom/settings', (route) =>
      route.fulfill({ json: paycomDefaults }),
    );
  });

  test('a viewer already in tomorrow sees, keeps and syncs the DSP day', async ({ page }) => {
    // 12:30 AM on 9/17 in New York is still 11:30 PM on 9/16 for the DSP.
    await page.clock.setFixedTime(new Date('2026-09-17T04:30:00Z'));
    const collectedAt = '2026-09-17T04:10:00Z';
    const synced: string[] = [];
    await page.route('**/api/dsp/jobs/meal-breaks?*', (route) =>
      route.fulfill({
        json: {
          date: new URL(route.request().url()).searchParams.get('date')!,
          scopeAvailable: true,
          paycom: {
            enabled: true,
            active: false,
            job: syncJob('succeeded', 'paycom.collect'),
            jobDate: null,
            collectedAt,
          },
          flex: {
            enabled: true,
            active: false,
            job: syncJob('succeeded', 'cortex.meal_breaks.collect'),
            jobDate: null,
            collectedAt,
          },
        } satisfies DailySyncStatus,
      }),
    );
    await page.route('**/api/dsp/jobs/meal-breaks', (route) => {
      synced.push(route.request().postDataJSON().date);
      return route.fulfill({
        status: 202,
        json: { date: synced.at(-1)!, jobs: [] } satisfies SyncStarted,
      });
    });
    await open(page, false, null);
    await expectDate(page, '2026-09-16');
    // The DSP's day is the last one that can be chosen, by button or by typing.
    await setDate(page, '2026-09-17');
    await expectDate(page, '2026-09-16');
    await expect(page.getByRole('button', { name: 'Today', exact: true })).toBeDisabled();
    await expect(page.getByRole('button', { name: 'Next day', exact: true })).toBeDisabled();
    // The sync happened "today" for the DSP, shown on the DSP's clock.
    await expect(page.getByRole('status', { name: 'Paycom sync' })).toContainText('11:10 PM');
    await page.getByRole('button', { name: 'Sync now', exact: true }).click();
    await expect.poll(() => synced).toEqual(['2026-09-16']);
    await page.getByRole('tab', { name: 'Timecard', exact: true }).click();
    await expectDate(page, '2026-09-16');
    await expect(
      page.getByLabel('Timecard timezones').getByText('America/Chicago', { exact: true }),
    ).toBeVisible();
    const dspId = new URL(page.url()).hash.split('/')[1]!;
    await page.evaluate(
      (id) => sessionStorage.setItem(`dispatch:paycom-date:${id}`, '2026-09-17'),
      dspId,
    );
    await page.reload();
    await expectDate(page, '2026-09-16');
    await setDate(page, '2026-09-15');
    await page.getByRole('tab', { name: 'Meal Breaks', exact: true }).click();
    await page.reload();
    await expectDate(page, '2026-09-15');
    await page.getByRole('button', { name: 'Today', exact: true }).click();
    await expectDate(page, '2026-09-16');
  });

  test('the page moves on to the new day at the DSP midnight, unless a past day was picked', async ({
    page,
  }) => {
    // 12:59 AM on 9/17 in New York, a minute before the DSP's own midnight.
    await page.clock.install({ time: new Date('2026-09-17T04:59:00Z') });
    await open(page, false, '2026-09-15');
    await page.getByRole('button', { name: 'Today', exact: true }).click();
    await expectDate(page, '2026-09-16');
    await page.clock.fastForward('02:00');
    await expectDate(page, '2026-09-17');
    await page.reload();
    await expectDate(page, '2026-09-17');

    await setDate(page, '2026-09-15');
    await page.clock.fastForward('24:00:00');
    // The calendar has moved on to the next day, and the page stays on the one picked.
    await page.getByRole('textbox', { name: 'Paycom date' }).click();
    await expect(page.locator('[data-day="2026-09-18"]')).toHaveAttribute('aria-current', 'date');
    await expectDate(page, '2026-09-15');
    await page.reload();
    await expectDate(page, '2026-09-15');
  });

  test('platform audit times follow the viewer clock, with no personal timezone setting', async ({
    page,
  }) => {
    await page.route(/\/api\/platform\/audit\?/, (route) =>
      route.fulfill({
        json: {
          events: [
            {
              id: 1,
              at: '2026-09-17T04:10:00Z',
              actorId: null,
              actorName: 'Avery Morgan',
              dspId: null,
              dspName: null,
              action: 'member.invited',
              detail: '',
              area: 'team',
              target: null,
              ref: null,
              changes: [],
            },
          ],
          total: 1,
          counts: { team: 1 },
          actors: [],
          dsps: [],
        } satisfies AuditPage,
      }),
    );
    await open(page, false, null);
    await page
      .getByRole('navigation', { name: 'Primary navigation' })
      .getByRole('button', { name: 'Settings', exact: true })
      .click();
    await page
      .getByRole('navigation', { name: 'Settings', exact: true })
      .getByRole('link', { name: 'Profile', exact: true })
      .click();
    await expect(page.getByText('Business timezone', { exact: true })).toBeVisible();
    await expect(page.getByLabel('Display timezone')).toHaveCount(0);
    await page.getByRole('button', { name: 'Exit view', exact: true }).click();
    await page.getByRole('link', { name: 'Audit log', exact: true }).click();
    // The platform log uses the viewer’s New York clock across DSPs.
    await expect(page.getByRole('heading', { name: /Sep 17/ })).toBeVisible();
    await expect(page.getByRole('listitem').filter({ hasText: 'Avery Morgan' })).toContainText(
      '12:10 AM',
    );
  });
});
