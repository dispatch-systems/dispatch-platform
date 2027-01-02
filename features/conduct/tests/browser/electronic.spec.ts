import type { Page } from '@playwright/test';
import {
  test,
  expect,
  login,
  openDsp,
  type Dispatch,
} from '../../../../core/shell/tests/support/fixtures.js';
import { capturedMail } from '../../../../core/shell/tests/support/mail-support.js';
import { collectNow } from '../../../../core/collection/tests/support/collect.js';
import type { Delivery, Destination } from '../../api/electronic.js';
import type { ConductHistory, ConductWriteup } from '../../api/index.js';

async function sentNotice(page: Page, dispatch: Dispatch) {
  const owner = await dispatch.client();
  const dsp = owner.session.dsps.find((d: { name: string }) => d.name === 'Northline Logistics');
  await owner.select(dsp.id);
  await owner.post('/api/dsp/profile', {
    name: dsp.name,
    abbreviation: 'NLL',
    stationCode: 'TST1',
    timezone: dsp.timezone,
  });
  await owner.select(dsp.id);
  const connected = await owner.post('/api/dsp/connections/cortex', {
    username: 'fixture@example.test',
    password: 'fixture-password',
  });
  expect(connected.value.status).toBe('ready');
  await collectNow(owner, 'associates', 'notice-roster');
  const history = (await owner.read('/api/dsp/conduct/writeups?status=waiting')) as ConductHistory;
  const record = history.writeups.find((w) => w.personName === 'Alex Parker')!;
  await login(page);
  await openDsp(page, dsp.name);
  await page.getByRole('link', { name: 'Conduct', exact: true }).click();
  await page.goto(`${new URL(page.url()).origin}/#dsp/${dsp.id}/conduct?writeup=${record.id}`);
  await page.getByRole('button', { name: 'Send', exact: true }).click();
  const dialog = page.getByRole('dialog', { name: 'Send electronically' });
  await dialog.getByRole('button', { name: 'Email', exact: true }).click();
  await expect(dialog.getByRole('combobox', { name: 'To' })).toContainText('al•••@example.com');
  await dialog.getByRole('button', { name: 'Send link and PIN' }).click();
  await expect(page.getByText('Signature requested', { exact: true })).toBeVisible();
  return { owner, path: '/api/dsp/conduct/writeups/' + record.id };
}

test('an employee matched to two Slack workspaces can receive a message in either', async ({
  page,
  dispatch,
}) => {
  const { path } = await sentNotice(page, dispatch);
  const delivery = path + '/electronic';
  await page.route('**' + delivery, async (route) => {
    if (route.request().method() !== 'GET') return route.continue();
    const response = await route.fetch();
    const data: Delivery = await response.json();
    const choices: Destination[] = ['North', 'South'].map((source) => ({
      channel: 'Slack',
      id: source,
      source,
      sender: '',
      recipient: 'alex',
      label: 'Alex Parker · ' + source,
    }));
    await route.fulfill({ response, json: { ...data, choices } satisfies Delivery });
  });
  await page.reload();
  await page.getByRole('button', { name: 'Replace link and PIN' }).click();
  const dialog = page.getByRole('dialog');
  await dialog.getByRole('button', { name: 'Slack' }).click();
  const to = dialog.getByRole('combobox', { name: 'To' });
  await expect(to.getByRole('option')).toHaveCount(2);
  await to.selectOption({ label: 'Alex Parker · South' });
  const submitted = page.waitForRequest((r) => r.url().endsWith(delivery) && r.method() === 'POST');
  await dialog.getByRole('button', { name: 'Replace link and PIN' }).click();
  expect((await submitted).postDataJSON().destination).toBe('South');
});

test('saving or printing an unchanged writeup keeps the pending invitation', async ({
  page,
  dispatch,
}) => {
  const { owner, path } = await sentNotice(page, dispatch);
  const delivery = path + '/electronic';
  const before = await owner.read(delivery);
  expect(before.active).toBeTruthy();
  await page.evaluate(() => {
    window.print = () => {};
  });
  for (const action of ['Save Only', 'Print']) {
    await page.getByRole('button', { name: 'Edit', exact: true }).click();
    await page.getByRole('button', { name: action, exact: true }).click();
    await expect(page.getByRole('button', { name: 'Edit', exact: true })).toBeVisible();
    const after = await owner.read(delivery);
    expect(after.active).toEqual(before.active);
    expect(after.version).toBe(before.version);
  }
});

test('Send from an unchanged edit cannot send another manager’s revision', async ({
  page,
  dispatch,
}) => {
  const { owner, path } = await sentNotice(page, dispatch);
  await page.getByRole('button', { name: 'Edit', exact: true }).click();
  const send = page.getByRole('button', { name: 'Send', exact: true });
  await expect(send).toBeEnabled();
  const w: ConductWriteup = await owner.read(path);
  const result = await owner.post(path, {
    person: w.person,
    category: w.categoryId,
    tier: w.tier,
    writtenOn: w.writtenOn,
    revision: w.revision,
    statement: 'A different incident.',
    prior: w.prior,
    plan: w.plan,
  });
  expect(result.status).toBe(200);
  await send.click();
  await expect(page.getByRole('alert')).toContainText('writeup changed');
  await expect(page.getByRole('dialog')).toHaveCount(0);
});

test('a pending confirmation cannot revoke a replacement invitation after a refresh', async ({
  page,
  dispatch,
}) => {
  const { owner, path } = await sentNotice(page, dispatch);
  const delivery = path + '/electronic';
  const before = await owner.read(delivery);
  await page.getByRole('button', { name: 'Revoke link' }).click();
  const dialog = page.getByRole('dialog', { name: 'Revoke link' });
  await expect(dialog).toBeVisible();
  const replaced = await owner.post(delivery, {
    revision: before.revision,
    version: before.version,
    action: 'replace',
    destination: before.active.destination,
    request: 'replacement-from-another-session',
  });
  expect(replaced.status).toBe(200);
  await page.evaluate(() => document.dispatchEvent(new Event('visibilitychange')));
  await expect(page.getByText('Replaced', { exact: true })).toBeAttached();
  await dialog.getByRole('button', { name: 'Revoke link' }).click();
  await expect(dialog.getByRole('alert')).toContainText('writeup changed');
  expect((await owner.read(delivery)).active).toBeTruthy();
});

for (const refusal of [false, true]) {
  test(`email to completed PDF, ${refusal ? 'refusal' : 'signature'} without an account`, async ({
    page,
    dispatch,
    browser,
  }) => {
    await sentNotice(page, dispatch);
    const mail = await capturedMail(dispatch.root, 'alex.parker@example.com');
    expect(mail.text).not.toContain('Alex Parker');
    const pin = /PIN: (\d{4})/.exec(mail.text)![1]!;
    const url = mail.text.split('\n').find((line) => line.includes('/#notice/'))!;
    expect(new URL(url).hostname).toBe('nll.localhost');
    const employee = await browser.newPage({ viewport: { width: 390, height: 844 } });
    try {
      await employee.goto(url);
      await expect(employee.getByRole('heading', { name: 'Enter PIN' })).toBeVisible();
      await expect(employee.getByText('Alex Parker')).toHaveCount(0);
      await employee.getByLabel('PIN', { exact: true }).fill(pin);
      await employee.getByRole('button', { name: 'Open writeup' }).click();
      await expect(employee.getByText('Alex Parker', { exact: true })).toBeVisible();
      await expect(employee.getByRole('link', { name: 'View original' })).toBeVisible();
      await employee.getByRole('button', { name: 'Continue to response' }).click();
      const sign = employee.getByRole('button', { name: 'Sign electronically' });
      await expect(sign).toBeDisabled();
      await employee.getByLabel('Employee comments').fill('My copy.');
      if (refusal) {
        await employee.getByRole('button', { name: 'Refuse to sign' }).click();
        await employee.getByRole('button', { name: 'Confirm refusal' }).click();
      } else {
        const pad = employee.getByLabel('Draw your signature');
        const box = (await pad.boundingBox())!;
        await employee.mouse.move(box.x + 5, box.y + 5);
        await employee.mouse.down();
        await employee.mouse.move(box.x + 30, box.y + 25);
        await pad.dispatchEvent('pointercancel', { pointerId: 1 });
        await employee.mouse.up();
        await expect(pad.locator('polyline')).toHaveCount(0);
        await employee.getByRole('button', { name: 'Type', exact: true }).click();
        await employee.getByLabel('Electronic signature').fill('Alex Parker');
        await expect(sign).toBeDisabled();
        await employee.getByRole('checkbox').check();
        await sign.click();
      }
      await expect(
        employee.getByRole('heading', {
          name: refusal ? 'Refused to sign' : 'Signed electronically',
        }),
      ).toBeVisible();
      await expect(employee.getByRole('link', { name: 'Download PDF' })).toBeVisible();
      const download = employee.waitForEvent('download');
      await employee.getByRole('link', { name: 'Download PDF' }).click();
      expect((await download).suggestedFilename()).toBe('Corrective Action Notice.pdf');
      await employee.reload();
      await employee.getByLabel('PIN', { exact: true }).fill(pin);
      await employee.getByRole('button', { name: 'Open writeup' }).click();
      await expect(employee.getByText('This link is closed.')).toBeVisible();
      await page.reload();
      await expect(page.getByText('My copy.', { exact: true })).toBeVisible();
      await expect(page.getByRole('button', { name: 'Send copy' })).toBeVisible();
      await expect(page.getByRole('button', { name: 'Mark signed' })).toHaveCount(0);
    } finally {
      await employee.close();
    }
  });
}
