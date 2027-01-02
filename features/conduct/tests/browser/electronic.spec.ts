import { test, expect, login, openDsp } from '../../../../core/shell/tests/support/fixtures.js';
import { capturedMail } from '../../../../core/shell/tests/support/mail-support.js';
import { collectNow } from '../../../../core/collection/tests/support/collect.js';
import type { ConductHistory } from '../../api/index.js';

for (const refusal of [false, true]) {
  test(`email to completed PDF, ${refusal ? 'refusal' : 'signature'} without an account`, async ({
    page,
    dispatch,
    browser,
  }) => {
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
    const history = (await owner.read(
      '/api/dsp/conduct/writeups?status=waiting',
    )) as ConductHistory;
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
