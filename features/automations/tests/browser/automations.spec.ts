import type { Page, Route } from '@playwright/test';
import type { AutomationsOverview } from '../../api/index.js';
import { test, expect, login, openDsp } from '../../../../core/shell/tests/support/fixtures.js';

// The seeded DSP has every feature switched on, its owner holds every permission, and it starts
// with a Shift reminder, off.

test('an automation is made from a template, and the list shows it switched on', async ({
  page,
}) => {
  await login(page);
  await openDsp(page, 'Northline Logistics');
  await page.getByRole('link', { name: 'Automations', exact: true }).click();
  await expect(page.getByRole('heading', { name: 'Automations', level: 1 })).toBeVisible();
  const switches = page.getByRole('switch', { name: 'Shift reminder on' });
  await expect(switches).toHaveCount(1);
  await expect(switches).not.toBeChecked();

  await page.getByRole('button', { name: 'New automation' }).first().click();
  await expect(page.getByRole('heading', { name: 'New automation', level: 1 })).toBeVisible();
  await page
    .getByRole('article')
    .filter({ hasText: 'Shift reminder' })
    .getByRole('button', { name: 'Use' })
    .click();
  await expect(page.getByRole('heading', { name: 'Shift reminder', level: 1 })).toBeVisible();
  await page.getByRole('checkbox', { name: 'Include backups' }).check();
  // Its time is picked from a menu of quarter hours.
  await page.getByRole('combobox', { name: 'Time' }).selectOption({ label: '7:15 PM' });
  await expect(page.getByRole('button', { name: 'Slack DM' })).toHaveCount(0);
  await page.getByRole('button', { name: 'Continue to delivery' }).click();
  await expect(page.getByRole('button', { name: 'Text (SMS)' })).toHaveAttribute(
    'aria-pressed',
    'true',
  );
  await page.getByRole('button', { name: 'Continue to message' }).click();
  await page.getByRole('button', { name: 'Continue to review' }).click();
  // With nobody scheduled tomorrow, the message reads as one example text.
  const example = page.getByText(
    "Hi Aisha, you're scheduled tomorrow, Thursday. Your shift starts at 10:20 AM.",
  );
  await expect(example).toBeVisible();
  const enable = page.getByRole('switch', { name: 'Enable automation' });
  await expect(enable).not.toBeChecked();
  // It stays while a change is read again, which it is saved only after.
  let answer!: () => void;
  const answered = new Promise<void>((resolve) => {
    answer = resolve;
  });
  await page.route('**/automations/preview?*', async (route) => {
    await answered;
    await route.continue();
  });
  await enable.check();
  const save = page.getByRole('button', { name: 'Save automation' });
  await expect(save).toBeDisabled();
  await expect(example).toBeVisible();
  answer();
  await save.click();

  await expect(page.getByRole('heading', { name: 'Automations', level: 1 })).toBeVisible();
  await expect(switches).toHaveCount(2);
  await expect(page.getByText('Everyone scheduled tomorrow and backups')).toBeVisible();
  await expect(page.getByText('Every day at 7:15 PM')).toBeVisible();
  await expect(switches.last()).toBeChecked();

  // A switch on its card turns it off at once, and it stays off.
  await switches.last().click();
  await expect(switches.last()).not.toBeChecked();
  await page.reload();
  await expect(switches).toHaveCount(2);
  await expect(page.getByRole('switch', { checked: true })).toHaveCount(0);
});

/** Opens the list and puts its switch on and off again, the answer to the first held until `answer`. */
async function switchTwice(page: Page) {
  await login(page);
  await openDsp(page, 'Northline Logistics');
  await page.getByRole('link', { name: 'Automations', exact: true }).click();
  const shift = page.getByRole('switch', { name: 'Shift reminder on' });
  await expect(shift).not.toBeChecked();
  const steps: string[] = [];
  let answer!: () => void;
  const held = new Promise<void>((resolve) => {
    answer = resolve;
  });
  await page.route('**/api/dsp/automations/*/switch', async (route) => {
    const { enabled } = route.request().postDataJSON() as { enabled: boolean };
    steps.push(enabled ? 'on' : 'off');
    const response = await route.fetch();
    if (enabled) await held;
    await route.fulfill({ response });
    steps.push(enabled ? 'on saved' : 'off saved');
  });
  await shift.click();
  await expect(shift).toBeChecked();
  await shift.click();
  await expect(shift).not.toBeChecked();
  return { shift, steps, answer };
}

test('a switch put on and off again before the first is saved ends where it was last put', async ({
  page,
}) => {
  const { shift, steps, answer } = await switchTwice(page);
  answer();
  await expect.poll(() => steps).toEqual(['on', 'on saved', 'off', 'off saved']);
  await expect(shift).not.toBeChecked();
  await page.reload();
  await expect(shift).not.toBeChecked();
});

test('a switch still waiting to be saved as its DSP is left is not sent, and says so', async ({
  page,
}) => {
  const { shift, steps, answer } = await switchTwice(page);
  await page.getByRole('button', { name: 'Exit view' }).click();
  await expect(shift).toHaveCount(0);
  answer();
  await expect(page.getByText('The request could not be completed.')).toBeVisible();
  await openDsp(page, 'Northline Logistics');
  await page.getByRole('link', { name: 'Automations', exact: true }).click();
  await expect(shift).toBeChecked();
  expect(steps).toEqual(['on', 'on saved']);
});

test('an editor with changes asks before it is left, by its own Back or the browser’s', async ({
  page,
}) => {
  await login(page);
  await openDsp(page, 'Northline Logistics');
  await page.getByRole('link', { name: 'Automations', exact: true }).click();
  await page.getByRole('button', { name: 'New automation' }).first().click();
  await page
    .getByRole('article')
    .filter({ hasText: 'Shift reminder' })
    .getByRole('button', { name: 'Use' })
    .click();
  const editor = page.getByRole('heading', { name: 'Shift reminder', level: 1 });
  await expect(editor).toBeVisible();
  const asks = page.getByRole('dialog', { name: 'Save changes?' });

  // Unchanged, Back just goes; changed, it asks, and Discard goes on.
  await page.getByRole('button', { name: 'Back' }).click();
  await expect(page.getByRole('heading', { name: 'New automation', level: 1 })).toBeVisible();
  await page
    .getByRole('article')
    .filter({ hasText: 'Shift reminder' })
    .getByRole('button', { name: 'Use' })
    .click();
  await page.getByRole('checkbox', { name: 'Include backups' }).check();
  await page.getByRole('button', { name: 'Back' }).click();
  await expect(asks).toBeVisible();
  await asks.getByRole('button', { name: 'Discard changes' }).click();
  await expect(page.getByRole('heading', { name: 'New automation', level: 1 })).toBeVisible();

  // The browser's Back asks too, and Save keeps what was written.
  await page
    .getByRole('article')
    .filter({ hasText: 'Shift reminder' })
    .getByRole('button', { name: 'Use' })
    .click();
  await page.getByRole('checkbox', { name: 'Include backups' }).check();
  await page.goBack();
  await expect(asks).toBeVisible();
  await expect(editor).toBeVisible();
  await asks.getByRole('button', { name: 'Save' }).click();
  await expect(asks).toBeHidden();
  await page.getByRole('link', { name: 'Automations', exact: true }).click();
  await expect(page.getByText('Everyone scheduled tomorrow and backups')).toBeVisible();
});

test('an editor takes no edit while it saves, and left then goes on once it has saved', async ({
  page,
}) => {
  await login(page);
  await openDsp(page, 'Northline Logistics');
  await page.getByRole('link', { name: 'Automations', exact: true }).click();
  await page.getByRole('button', { name: 'Shift reminder', exact: true }).click();
  await page.getByRole('button', { name: /^Schedule/ }).click();
  await page.getByRole('checkbox', { name: 'Include backups' }).check();
  await page.getByRole('button', { name: 'Done' }).click();
  await page.getByRole('button', { name: 'Review', exact: true }).click();

  let answer!: () => void;
  const held = new Promise<void>((resolve) => {
    answer = resolve;
  });
  await page.route('**/api/dsp/automations/*/save', async (route) => {
    await held;
    await route.continue();
  });
  // Pressed where it's drawn, as it can't be used.
  const enable = page.getByRole('switch', { name: 'Enable automation' });
  const press = () => enable.click({ force: true });
  // Refused, it is where it was, to be saved again.
  await page.route(
    '**/api/dsp/automations/*/save',
    async (route) => {
      await press();
      await route.abort();
    },
    { times: 1 },
  );
  const save = page.getByRole('button', { name: 'Save changes' });
  await save.click();
  await expect(page.getByRole('alert')).toBeVisible();
  await expect(save).toBeFocused();
  const saving = page.waitForRequest('**/api/dsp/automations/*/save');
  await save.click();
  await saving;
  await press();
  await expect(enable).not.toBeChecked();
  // Its History, in place of the list a save ends on.
  const history = page.getByRole('tab', { name: 'History' });
  await history.click();
  await expect(history).toHaveAttribute('aria-selected', 'false');
  await expect(page.getByRole('dialog', { name: 'Save changes?' })).toHaveCount(0);
  answer();
  await expect(history).toHaveAttribute('aria-selected', 'true');
  await page.getByRole('button', { name: 'Back', exact: true }).click();
  await expect(page.getByText('Everyone scheduled tomorrow and backups')).toBeVisible();
  await expect(page.getByRole('switch', { name: 'Shift reminder on' })).not.toBeChecked();
});

test('the list opens on what was asked for ahead, without asking again', async ({ page }) => {
  await login(page);
  let asked = 0;
  page.on('request', (request) => {
    if (new URL(request.url()).pathname === '/api/dsp/automations') asked++;
  });
  const read = page.waitForResponse('**/api/dsp/automations');
  await openDsp(page, 'Northline Logistics');
  const link = page.getByRole('link', { name: 'Automations', exact: true });
  await link.hover();
  await read;
  await link.click();
  await page.getByRole('button', { name: 'New automation' }).first().click();
  await expect(page.getByRole('heading', { name: 'New automation' })).toBeVisible();
  expect(asked).toBe(1);
});

test('coming back to an automation edits it as it is saved now, not as the list last read it', async ({
  page,
}) => {
  await login(page);
  await openDsp(page, 'Northline Logistics');
  await page.getByRole('link', { name: 'Automations', exact: true }).click();
  await page.getByRole('button', { name: 'Shift reminder', exact: true }).click();
  const schedule = page.getByRole('button', { name: /^Schedule/ });
  await expect(schedule).toContainText('Every day');
  await expect(schedule).not.toContainText('Includes backups');
  await page.getByRole('link', { name: 'Home Page', exact: true }).click();
  await expect(schedule).toHaveCount(0);

  // Another manager adds the backups a moment later.
  const overviews = '**/api/dsp/automations';
  const answer = async (route: Route, backups: boolean, sent?: Promise<void>) => {
    const response = await route.fetch();
    const overview = (await response.json()) as AutomationsOverview;
    for (const automation of overview.automations) automation.backups = backups;
    await sent;
    await route.fulfill({ json: overview });
  };
  await page.route(overviews, (route) => answer(route, true));
  await page.goBack();
  await expect(schedule).toContainText('Includes backups');

  // Nor as a read already on its way as it is opened has it: they take the backups off again
  // while the list is being read.
  await page.getByRole('button', { name: 'Back', exact: true }).click();
  const shift = page.getByRole('button', { name: 'Shift reminder', exact: true });
  await expect(shift).toBeVisible();
  await page.route(overviews, (route) => answer(route, false));
  let send!: () => void;
  const sent = new Promise<void>((resolve) => {
    send = resolve;
  });
  const reading = new Promise<void>((resolve) => {
    void page.route(
      overviews,
      (route) => {
        resolve();
        return answer(route, true, sent);
      },
      { times: 1 },
    );
  });
  await page.evaluate(() => window.dispatchEvent(new Event('online')));
  await reading;
  await shift.click();
  send();
  await expect(schedule).toContainText('Every day');
  await expect(schedule).not.toContainText('Includes backups');
});
