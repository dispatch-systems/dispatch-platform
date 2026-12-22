import test from 'node:test';
import assert from 'node:assert/strict';
import { demo, fixture } from '../../../../core/shell/tests/support/support.js';

const route = '/api/dsp/automations';

test('an automation is made from a template, changed, tested, switched and deleted by those who may, and a message or time that is not one is refused', async (t) => {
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

  const sample = await owner.read(
    `${route}/preview?sample=1&message=${encodeURIComponent(template.message)}`,
  );
  assert.deepEqual(sample, { example: template.sample });
  assert.equal((await owner.get(`${route}/preview?weekday=7`)).status, 400);
  assert.equal((await owner.get(`${route}/preview?sendAt=25:00`)).status, 400);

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
    { ...input, sendAt: '' },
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
  // Its switch turns it on and off alone: what was saved stays, whoever saved it.
  const turn = `${route}/${added.value.id}/switch`;
  const on = await owner.post(turn, { enabled: true });
  assert.equal(on.status, 200, on.body);
  assert.equal(typeof on.value.nextAt, 'number');
  assert.deepEqual({ ...on.value, enabled: false, nextAt: null }, saved.value);
  assert.equal((await owner.post(turn, { enabled: true, backups: false })).status, 400);
  assert.deepEqual((await owner.post(turn, { enabled: false })).value, saved.value);
  // Nor does it turn on one that has no phone to send from, or no time.
  for (const [changed, status, code] of [
    [{ phone: 'phone_gone' }, 409, /automations_no_phone/],
    [{ sendAt: '' }, 400, /invalid_input/],
  ] as const) {
    const off = { ...input, enabled: false, ...changed };
    const kept = await owner.post(`${route}/${added.value.id}/save`, off);
    assert.equal(kept.status, 200, kept.body);
    const refused = await owner.post(turn, { enabled: true });
    assert.equal(refused.status, status, refused.body);
    assert.match(refused.body, code);
  }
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
  assert.equal((await member.post(`${route}/${added.value.id}/prepare`, {})).status, 403);
  assert.equal((await member.get(`${route}/${added.value.id}/review?ticket=missing`)).status, 403);
  assert.equal((await member.post(`${route}/${added.value.id}/run`, {})).status, 403);
  assert.equal((await member.post(turn, { enabled: true })).status, 403);
  assert.equal((await member.post(`${route}/${added.value.id}/delete`, {})).status, 403);

  // A test goes from a connected phone to the number given, for one who may text from that
  // phone themselves: changing automations alone sends nothing by hand.
  const sent = { template: template.id, message: template.message, phone: phone.id };
  const test = { ...sent, to: '(206) 555-0199' };
  assert.equal((await owner.post(`${route}/test`, test)).status, 200);
  // Only the channel belongs in the test event. The delivery queue owns the addresses.
  const audit = await owner.read('/api/platform/audit');
  const event = audit.events.find((e: { action: string }) => e.action === 'automations.test_sent');
  assert.equal(event.detail, template.name);
  assert.deepEqual(event.changes, [{ field: 'channel', from: null, to: 'SMS' }]);
  const gone = await owner.post(`${route}/test`, { ...test, phone: 'phone_gone' });
  assert.match(gone.body, /automations_no_phone/);
  const role = await owner.post('/api/dsp/roles', {
    name: 'Scheduler',
    permissions: ['automations.manage'],
  });
  const members = (await owner.get('/api/dsp/members')).value;
  const memberId = members.find((m: { email: string }) => m.email === demo.member).id;
  await owner.post(`/api/dsp/members/${memberId}`, { role: role.value.id });
  await member.select(north.id);
  const shown = await member.get(route);
  assert.equal(shown.status, 200, shown.body);
  const refused = await member.post(`${route}/test`, test);
  assert.equal(refused.status, 403, refused.body);
  assert.match(refused.body, /automations_test_refused/);
  const texting = { name: 'Scheduler', permissions: ['automations.manage', 'communications.use'] };
  // A change to who may do what ends each view of the DSP, so each picks it again.
  await owner.select(north.id);
  const granted = await owner.post(`/api/dsp/roles/${role.value.id}`, texting);
  assert.equal(granted.status, 200, granted.body);
  await Promise.all([owner.select(north.id), member.select(north.id)]);
  assert.equal((await member.post(`${route}/test`, test)).status, 200);

  assert.equal((await owner.post(`${route}/${added.value.id}/delete`, {})).status, 200);
  assert.deepEqual((await owner.get(route)).value.automations, kept);
  assert.equal((await owner.get(`${route}/${added.value.id}/runs`)).status, 404);
});

test('weekly delivery preserves overrides on edit and refuses unknown Slack workspaces', async (t) => {
  const f = await fixture();
  t.after(f.close);
  const owner = await f.client();
  const north = owner.session.dsps.find((d: { name: string }) => d.name === 'Northline Logistics');
  await owner.select(north.id);
  const { phones, templates } = await owner.read(route);
  const weekly = templates.find((t: { id: string }) => t.id === 'weekly_schedule');
  const delivery = {
    method: 'sms',
    team: '',
    phone: phones[0].id,
    sender: 'Scheduling',
    account: '',
    number: '',
  };
  const options = {
    weekday: 5,
    names: true,
    daysOff: false,
    delivery,
    overrides: [{ code: 'AB', delivery: { ...delivery, number: 'unavailable' } }],
  };
  const input = {
    options,
    enabled: true,
    sendAt: '18:00',
    backups: true,
    phone: delivery.phone,
    message: weekly.message,
  };
  const create = (value: typeof options) =>
    owner.post(route, { ...input, options: value, template: weekly.id });
  assert.equal((await create({ ...options, weekday: 7 })).status, 400);
  assert.equal(
    (await create({ ...options, delivery: { ...delivery, method: 'slack', team: 'Tmissing' } }))
      .status,
    409,
  );
  const saved = await create(options);
  assert.equal(saved.status, 201, saved.body);
  assert.deepEqual(saved.value.options, options);
  const edit = await owner.post(route + '/' + saved.value.id + '/save', {
    ...input,
    enabled: false,
  });
  assert.deepEqual(edit.value.options, options);
});
