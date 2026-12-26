import test from 'node:test';
import assert from 'node:assert/strict';
import { fixture, until } from '../../../core/shell/tests/support/support.js';
import { collectNow } from '../../../core/collection/tests/support/collect.js';
import { connect } from '../../../features/slack/tests/support/slack.js';
import { collectRoster } from '../../../features/driver_profiles/tests/support/roster.js';
import type { Preview, RunReview } from '../../../features/automations/api/index.js';

test('a manual run requires a current selection and claims the weekly slot only on confirmation', async (t) => {
  const f = await fixture();
  t.after(f.close);
  const owner = await f.client();
  await collectRoster(owner);
  const route = '/api/dsp/automations';
  const { phones } = await owner.read(route);
  const input = {
    enabled: false,
    sendAt: '',
    backups: true,
    message: 'Hi {first_name}',
    phone: phones[0].id,
  };
  const added = await owner.post(route, { ...input, template: 'weekly_schedule' });
  assert.equal(added.status, 201, added.body);
  assert.equal(added.value.nextAt, null);
  const path = route + '/' + added.value.id;
  const prepared = await owner.post(path + '/prepare', {});
  assert.equal(prepared.status, 200, prepared.body);
  const { ticket } = prepared.value;
  const read = () => owner.read(path + '/review?ticket=' + ticket) as Promise<RunReview | null>;
  await until(async () => !!(await read()));
  const review = (await read())!;
  // Cam has four primary shifts, a Wednesday backup and two days off.
  const preview: Preview = await owner.read(
    route + '/preview?template=weekly_schedule&backups=0&daysOff=1&message=%7Bweekly_schedule%7D',
  );
  const cam = preview.people.find((person) => person.name === 'Cam Hayes')!;
  assert.equal(cam.shifts, 4);
  assert.doesNotMatch(cam.text, /Wed|Backup/);
  assert.equal(cam.text.match(/ - Off/g)?.length, 2);
  const eligible = review.people.filter((p) => p.code && !p.skipped);
  assert.ok(eligible.length > 1);
  const first = eligible[0]!;
  const run = (selected: unknown[], revision = review.revision) =>
    owner.post(path + '/run', { ticket, revision, selected });
  for (const selection of [[], ['not-listed'], [first.code, first.code]]) {
    assert.equal((await run(selection)).status, 400);
  }
  const changed = await owner.post(path + '/save', {
    ...input,
    options: added.value.options,
    message: 'Updated {first_name}',
  });
  assert.equal(changed.status, 200, changed.body);
  assert.equal((await run([first.code])).status, 409);
  assert.deepEqual((await owner.read(path + '/runs')).runs, []);
  const fresh = (await read())!;
  const confirmed = await run([first.code], fresh.revision);
  assert.equal(confirmed.status, 200, confirmed.body);
  const [history] = (await owner.read(path + '/runs')).runs;
  assert.ok(history.manualBy);
  assert.equal(history.asked, 1);
  const went = await owner.read(`${path}/runs/${history.id}`);
  assert.deepEqual(went.run, history);
  assert.deepEqual(
    went.texts.map((t: { name: string }) => t.name),
    [first.name],
  );
  assert.match(went.texts[0].body, /^Updated /);
  assert.equal((await run([first.code], fresh.revision)).status, 409);
  assert.equal((await owner.post(path + '/prepare', {})).status, 409);
});

test('an employee test queues only the reviewed schedule and contact, without claiming a run', async (t) => {
  const f = await fixture();
  t.after(f.close);
  const owner = await f.client();
  const north = await collectRoster(owner);
  await collectNow(owner, 'shifts', 'employee-test');
  const connected = await connect(owner);
  assert.equal(connected.status, 200, connected.body);
  assert.equal(connected.value.workspaces.length, 1);
  const { teamId } = connected.value.workspaces[0];
  const route = '/api/dsp/automations';
  const message = 'Hi {first_name}!\n{weekly_schedule}';
  // The overview omits workspaces until Slack has synced active members.
  // Wait for Jordan's match before reviewing the destination.
  const weekly = route + '/preview?template=weekly_schedule&message=' + encodeURIComponent(message);
  await until(async () => {
    const result: Preview = await owner.read(weekly);
    return result.people.some(
      (p) => p.name === 'Jordan Ellis' && p.accounts.some((a) => a.team === teamId),
    );
  });
  const { phones, automations, workspaces } = await owner.read(route);
  const [phone] = phones;
  const team = workspaces.find((w: { id: string }) => w.id === teamId);
  assert.ok(team);
  const preview: Preview = await owner.read(weekly);
  const jordan = preview.people.find((p) => p.name === 'Jordan Ellis')!;
  const account = jordan.accounts.find((a) => a.team === team.id)!;
  const delivery = {
    method: 'sms',
    phone: phone.id,
    team: team.id,
    sender: 'Dispatch',
    number: '',
    account: '',
  };
  const sms = {
    id: '',
    template: 'weekly_schedule',
    sendAt: '',
    message,
    backups: false,
    code: jordan.code,
    revision: jordan.revision,
    request: 'a'.repeat(32),
    channel: 'sms',
    source: phone.number,
    options: { delivery },
  };
  const send = (body: unknown) => owner.post(route + '/test/employee', body);
  assert.equal((await send({ ...sms, to: '(206) 555-0199' })).status, 400);
  assert.equal((await send({ ...sms, message: 'Changed' })).status, 409);
  assert.equal(
    (await send({ ...sms, code: preview.people.find((p) => p.name === 'Cam Hayes')!.code })).status,
    409,
  );
  assert.equal(
    (await send({ ...sms, options: { delivery: { ...delivery, number: 'missing' } } })).status,
    409,
  );
  const member = await f.client('member@dispatch.test');
  await member.select(north.id);
  assert.equal((await member.post(route + '/test/employee', sms)).status, 403);
  const chat = {
    ...sms,
    request: 'b'.repeat(32),
    channel: 'slack',
    source: team.name,
    options: { delivery: { ...delivery, method: 'slack' } },
  };
  const queued = () =>
    f.people(
      north.id,
      (db) =>
        [
          db
            .prepare(
              "SELECT device,number,body FROM communications_automated_texts WHERE automation='test'",
            )
            .all(),
          db
            .prepare(
              "SELECT team_id,user_id,body FROM communications_automated_chat WHERE automation='test'",
            )
            .all(),
        ] as const,
    );
  // A failure in the platform audit log must leave neither queue ready to deliver.
  const platform = 'data/platform/accounts.sqlite';
  f.database(platform, (db) =>
    db.exec(`CREATE TRIGGER refuse_test BEFORE INSERT ON audit
      WHEN NEW.action = 'automations.test_sent' BEGIN SELECT RAISE(ABORT, 'audit unavailable'); END`),
  );
  try {
    for (const request of [sms, chat]) assert.equal((await send(request)).status, 500);
    assert.deepEqual(queued(), [[], []]);
  } finally {
    f.database(platform, (db) => db.exec('DROP TRIGGER refuse_test'));
  }
  // Both writes succeed. Only the DSP commit sees the deferred violation.
  const deferred = `CREATE TABLE missing_parent (id INTEGER PRIMARY KEY);
    CREATE TABLE reject_commit (id INTEGER REFERENCES missing_parent(id) DEFERRABLE INITIALLY DEFERRED);`;
  const cleanup = 'DROP TABLE reject_commit; DROP TABLE missing_parent';
  f.people(north.id, (db) =>
    db.exec(`${deferred}
      CREATE TRIGGER reject_sms AFTER INSERT ON communications_automated_texts
        BEGIN INSERT INTO reject_commit VALUES (1); END;
      CREATE TRIGGER reject_chat AFTER INSERT ON communications_automated_chat
        BEGIN INSERT INTO reject_commit VALUES (1); END;`),
  );
  try {
    for (const request of [sms, chat]) assert.equal((await send(request)).status, 500);
    assert.deepEqual(queued(), [[], []]);
    const audit = await owner.read('/api/platform/audit');
    assert.equal(
      audit.events.filter((event: { action: string }) => event.action === 'automations.test_sent')
        .length,
      0,
    );
  } finally {
    f.people(north.id, (db) =>
      db.exec(`DROP TRIGGER reject_sms; DROP TRIGGER reject_chat; ${cleanup}`),
    );
  }
  // Lose the platform commit after the DSP saved its held message. On retry
  // the abandoned request must be discarded and the audit must be written.
  f.database(platform, (db) =>
    db.exec(`${deferred}
      CREATE TRIGGER reject_audit AFTER INSERT ON audit WHEN NEW.action='automations.test_sent'
        BEGIN INSERT INTO reject_commit VALUES (1); END;`),
  );
  try {
    assert.equal((await send(sms)).status, 500);
  } finally {
    f.database(platform, (db) => db.exec(`DROP TRIGGER reject_audit; ${cleanup}`));
  }
  assert.equal((await send(sms)).status, 200);

  // Stop after both commits but before Slack becomes eligible for delivery.
  // A new process must recognize the receipt without a second audit or post.
  f.database(platform, (db) =>
    db.exec(`CREATE TRIGGER hold_receipt BEFORE DELETE ON communications_audit_receipts
      BEGIN SELECT RAISE(ABORT, 'release unavailable'); END`),
  );
  const held = () =>
    f.people(north.id, (db) =>
      db
        .prepare(
          "SELECT 1 FROM communications_automated_chat WHERE automation='test' AND pending_audit IS NOT NULL",
        )
        .get(),
    );
  try {
    assert.equal((await send(chat)).status, 200);
    assert.ok(held());
  } finally {
    f.database(platform, (db) => db.exec('DROP TRIGGER hold_receipt'));
  }
  await f.stop();
  await f.start();
  for (const request of [sms, chat]) {
    const sent = await send(request);
    assert.equal(sent.status, 200, sent.body);
    assert.equal((await send(request)).status, 200);
  }
  assert.equal(held(), undefined);
  const [texts, chats] = queued();
  assert.equal(texts.length, 1);
  assert.equal(texts[0]!.device, phone.id);
  const person = await owner.read('/api/dsp/people/' + jordan.code);
  assert.equal(texts[0]!.number, '+1' + person.phones[0].replace(/\D/g, '').slice(-10));
  assert.match(jordan.text, /^Hi Jordan!\n\w+ \d+ - \d+:\d+/);
  assert.equal(texts[0]!.body, jordan.text);
  assert.equal(chats.length, 1);
  assert.deepEqual({ ...chats[0] }, { team_id: team.id, user_id: account.id, body: jordan.text });
  const { events } = await owner.read('/api/platform/audit');
  const tests = events.filter(
    (event: { action: string }) => event.action === 'automations.test_sent',
  );
  assert.deepEqual(
    tests.map((event: { changes: { to: string }[] }) => event.changes[0]?.to).sort(),
    ['SMS', 'Slack'],
  );
  // A sample goes to the member picked, and to no one outside the workspace.
  const sample = {
    template: 'weekly_schedule',
    message: 'Sample for {first_name}',
    team: team.id,
    sender: ' Scheduling ',
    to: account.id,
  };
  const stranger = await owner.post(route + '/test', { ...sample, to: 'U0MISSING' });
  assert.equal(stranger.status, 409);
  assert.match(stranger.body, /automations_no_workspace/);
  const sampled = await owner.post(route + '/test', sample);
  assert.equal(sampled.status, 200, sampled.body);
  assert.deepEqual(
    queued()[1].map((row) => ({ ...row })),
    [
      { team_id: team.id, user_id: account.id, body: jordan.text },
      { team_id: team.id, user_id: account.id, body: 'Sample for Aisha' },
    ],
  );
  // Midnight has passed, so the next scheduled run previews a later day.
  // A test sent now must still use tomorrow's shift in the DSP's timezone.
  const reminder = automations.find((a: { template: string }) => a.template === 'shift_reminder');
  const url =
    route + '/preview?template=shift_reminder&message=' + encodeURIComponent(reminder.message);
  const immediate: Preview = await owner.read(url);
  const next: Preview = await owner.read(url + '&sendAt=00:00');
  const personForTest = immediate.people.find((p) => p.code && p.numbers.length)!;
  const now = await send({
    ...sms,
    id: reminder.id,
    template: reminder.template,
    message: reminder.message,
    sendAt: '00:00',
    code: personForTest.code,
    revision: personForTest.revision,
    request: 'c'.repeat(32),
  });
  assert.equal(now.status, 200, now.body);
  assert.notEqual(immediate.day, next.day);
  assert.equal(immediate.canTest, true);
  assert.equal(next.canTest, false);
  const blank: Preview = await owner.read(route + '/preview?template=shift_reminder&backups=1');
  assert.equal(blank.canTest, false);
  assert.deepEqual((await owner.read(route)).automations, automations);
  assert.deepEqual((await owner.read(route + '/' + automations[0].id + '/runs')).runs, []);
});
