import test from 'node:test';
import assert from 'node:assert/strict';
import { demo, fixture } from '../../../../core/shell/tests/support/support.js';

const route = '/api/dsp/automations';

test('an automation is made from a template, changed, switched and deleted by those who may, and a message or time that is not one is refused', async (t) => {
  const f = await fixture();
  t.after(f.close);
  const owner = await f.client();
  const north = owner.session.dsps.find((d: { name: string }) => d.name === 'Northline Logistics');
  await owner.select(north.id);
  const overview = await owner.get(route);
  assert.equal(overview.status, 200, overview.body);
  // The demo DSP starts with a Shift reminder, off.
  const kept = overview.value.automations;
  assert.deepEqual(
    kept.map((each: { name: string; enabled: boolean }) => [each.name, each.enabled]),
    [['Shift reminder', false]],
  );
  const [template] = overview.value.templates;
  assert.equal(template.id, 'shift_reminder');
  assert.match(template.sample, /^Hi Aisha, you're scheduled tomorrow, Thursday\./);

  // The demo DSP's one connected phone, which the demo's reminder sends from.
  const [phone] = overview.value.phones;
  assert.equal(typeof phone.name, 'string');
  assert.equal(kept[0].phone, phone.id);
  const input = {
    enabled: true,
    sendAt: '18:00',
    backups: false,
    phone: phone.id,
    message: template.message,
  };
  for (const refused of [
    { ...input, sendAt: '6pm' },
    { ...input, message: ' ' },
    { ...input, template: 'nothing' },
  ]) {
    const answer = await owner.post(route, { template: template.id, ...refused });
    assert.equal(answer.status, 400, answer.body);
  }
  // One switched on sends from a phone the DSP has connected; one off may name none yet.
  const unknown = await owner.post(route, { template: template.id, ...input, phone: 'phone_gone' });
  assert.equal(unknown.status, 409, unknown.body);
  assert.match(unknown.body, /automations_no_phone/);
  const added = await owner.post(route, { template: template.id, ...input });
  assert.equal(added.status, 201, added.body);
  assert.equal(added.value.name, 'Shift reminder');
  assert.equal(typeof added.value.nextAt, 'number');

  const saved = await owner.post(`${route}/${added.value.id}/save`, {
    ...input,
    enabled: false,
    backups: true,
    message: 'See you {day}, {first_name}',
  });
  assert.equal(saved.status, 200, saved.body);
  assert.deepEqual(
    [saved.value.enabled, saved.value.backups, saved.value.nextAt],
    [false, true, null],
  );
  const preview = await owner.get(
    `${route}/preview?message=${encodeURIComponent('Hi {first_name}')}&backups=0`,
  );
  assert.equal(preview.status, 200, preview.body);
  assert.match(preview.value.day, /^\d{4}-\d{2}-\d{2}$/);
  const history = await owner.get(`${route}/${added.value.id}/runs`);
  assert.deepEqual(history.value, { runs: [] });

  // No default role holds its permissions, so a member is refused until a role grants them.
  const member = await f.client(demo.member);
  await member.select(north.id);
  assert.equal((await member.get(route)).status, 403);
  assert.equal((await member.post(`${route}/${added.value.id}/delete`, {})).status, 403);

  assert.equal((await owner.post(`${route}/${added.value.id}/delete`, {})).status, 200);
  assert.deepEqual((await owner.get(route)).value.automations, kept);
  assert.equal((await owner.get(`${route}/${added.value.id}/runs`)).status, 404);
});
