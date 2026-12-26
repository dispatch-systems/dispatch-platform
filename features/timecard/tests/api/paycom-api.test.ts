import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import type { DatabaseSync } from 'node:sqlite';
import type { Person } from '../../../../core/manifest/api/generated/Person.js';
import { fixture, until } from '../../../../core/shell/tests/support/support.js';
import { localDate } from '../../../../core/shell/frontend/lib/day.js';
import { paycomApi } from '../../../../collectors/paycom/tests/support/paycom-api.js';

type Check = { id: string; state: string; error?: string };

// The server reaches a stand-in for Paycom's API and has no browser to start: a connection
// that asked for one would fail here.
test("a DSP connected through Paycom's API is checked function by function, then collects its timecards with no browser", async (t) => {
  // Where Summit Delivery is.
  const zone = 'America/Denver';
  const today = localDate(zone);
  const at = (clock: string) => `${today}T${clock}`;
  const avery = {
    code: 'A001',
    phone: '555-010-0001',
    email: 'avery.morgan@example.invalid',
    name: 'Morgan, Avery',
    department: 'Delivery',
    station: 'DCK6',
    position: 'Delivery associate',
    punches: [
      { at: at('08:00'), type: 'ID' },
      { at: at('12:00'), type: 'OL' },
      { at: at('12:30'), type: 'IL' },
      { at: at('17:00'), type: 'OD' },
    ],
  };
  const api = await paycomApi({
    sid: 'SID123',
    token: 'synthetic-token',
    employees: [
      avery,
      {
        code: 'A002',
        name: 'Ellis, Jordan',
        department: 'Delivery',
        station: 'DCK6',
        position: 'Delivery associate',
        punches: [{ at: at('09:10'), type: 'ID' }],
      },
      {
        code: 'A003',
        onLeave: true,
        name: 'Reed, Morgan',
        department: 'Operations',
        station: 'DCK6',
        position: 'Dispatcher',
        punches: [],
      },
    ],
  });
  t.after(api.close);
  const f = await fixture({ env: { DISPATCH_FIXTURE_PROVIDER_URL: api.url } });
  t.after(f.close);
  const owner = await f.client();
  const dsp = owner.session.dsps.find((d: { name: string }) => d.name === 'Summit Delivery');
  assert.equal(dsp.timezone, zone);
  await owner.select(dsp.id);
  const connect = (credentials: object) => owner.post('/api/dsp/connections/paycom', credentials);
  /** Each check of the connection, by how it went. */
  const checks = async () =>
    Object.fromEntries(
      (await owner.read('/api/dsp/connections/paycom')).checks.map((check: Check) => [
        check.id,
        check.error ?? check.state,
      ]),
    );

  // A Token Paycom doesn't take: nothing further is asked.
  const refused = await connect({ sid: 'SID123', token: 'another-token' });
  assert.deepEqual([refused.status, refused.value.error], [409, 'paycom_api_refused']);
  assert.deepEqual(await checks(), {
    credentials: 'paycom_api_refused',
    employee_directory: 'waiting',
    employee: 'waiting',
    punch_history: 'waiting',
    punch_audit: 'waiting',
    labor_allocation_categories: 'waiting',
    pay_period: 'waiting',
  });

  // A function left off, and no pay period to count from: the card can name both.
  api.off.add('punchhistory');
  const off = await connect({ sid: 'SID123', token: 'synthetic-token' });
  assert.deepEqual([off.status, off.value.error], [409, 'paycom_api_function_off']);
  assert.deepEqual(await checks(), {
    credentials: 'passed',
    employee_directory: 'passed',
    employee: 'passed',
    punch_history: 'paycom_api_function_off',
    punch_audit: 'passed',
    labor_allocation_categories: 'passed',
    pay_period: 'paycom_period_required',
  });
  assert.equal((await owner.read('/api/dsp/connections/paycom')).status, 'error');

  // Everything on, and a Sunday its pay periods are counted from.
  api.off.clear();
  const sunday = new Date(`${today}T00:00:00Z`);
  sunday.setUTCDate(sunday.getUTCDate() - sunday.getUTCDay() - 14);
  const ready = await connect({
    sid: 'SID123',
    token: 'synthetic-token',
    periodStart: sunday.toISOString().slice(0, 10),
  });
  assert.equal(ready.status, 200, ready.body);
  assert.equal(ready.value.status, 'ready');
  assert.deepEqual(new Set(Object.values(await checks())), new Set(['passed']));
  const vault = fs.readFileSync(path.join(f.root, 'dsps', dsp.id, 'secrets/paycom.enc'), 'utf8');
  assert(!vault.includes('synthetic-token') && !vault.includes('SID123'));

  const run = async (requestId: string) => {
    api.answered.length = 0;
    api.punchesAsked.length = 0;
    const queued = await owner.post('/api/dsp/jobs', { requestId });
    assert.equal(queued.status, 202, queued.body);
    let finished: {
      id: string;
      status: string;
      error: string | null;
      metrics: { method?: string }[];
    };
    await until(async () => {
      finished = (await owner.read('/api/dsp/jobs')).find(
        (job: { id: string }) => job.id === queued.value.id,
      );
      return ['succeeded', 'failed'].includes(finished?.status);
    });
    return finished!;
  };
  const collect = async (requestId: string) => {
    const finished = await run(requestId);
    assert.equal(finished.status, 'succeeded', JSON.stringify(finished));
    assert.equal(finished.metrics[0]?.method, 'api');
  };
  // Throttled a few times over, it waits as it is asked to and goes on.
  api.throttled = 3;
  await collect('api');
  // The roster came a page at a time, each employee's punches from their own history.
  assert(api.answered.some((request) => request.startsWith('v1/employeedirectory?eestatus=A')));
  assert(api.answered.some((request) => request.includes('page=2')));
  const employees = async () => {
    const listed = (await owner.get('/api/dsp/employees')).value.employees;
    return listed.map((row: { code: string; position: string; active: boolean }) => [
      row.code,
      row.position,
      row.active,
    ]);
  };
  // Someone on leave is still on the roster.
  const roster = [
    ['A001', 'Delivery associate', true],
    ['A002', 'Delivery associate', true],
    ['A003', 'Dispatcher', true],
  ];
  assert.deepEqual(await employees(), roster);
  const { rows, collectedAt } = (await owner.get(`/api/dsp/timecards?date=${today}`)).value;
  // A punch made once the first was read may be missing, so it's collected as of before that.
  assert(Date.parse(collectedAt) <= api.punchesAsked[0]!);
  const card = (code: string) =>
    rows.find((row: { employeeCode: string }) => row.employeeCode === code);
  assert.equal(card('A001').hours, 8.5);
  assert.deepEqual(
    card('A001').punches.map((punch: { in: string; out: string }) => [punch.in, punch.out]),
    [
      ['08:00 AM', '12:00 PM'],
      ['12:30 PM', '05:00 PM'],
    ],
  );
  assert.equal(card('A002').status, 'Missing punch');

  // How to reach each is kept from their record, to match people by: no member is shown it.
  const contacts = (db: DatabaseSync) =>
    db.prepare('SELECT code,phone,email FROM paycom_contacts ORDER BY code').all();
  assert.deepEqual(
    f.collector(dsp.id, contacts).map((contact) => ({ ...contact })),
    [
      { code: 'A001', phone: '555-010-0001', email: 'avery.morgan@example.invalid' },
      { code: 'A002', phone: '', email: '' },
      { code: 'A003', phone: '', email: '' },
    ],
  );
  // Driver Match assigns the collected IDs after the job reports success.
  await until(async () => {
    const response = await owner.get('/api/dsp/people');
    assert.doesNotMatch(response.body, /555\D{0,2}010\D{0,2}0001|avery\.morgan/);
    assert.equal(response.status, 200, response.body);
    const people: Person[] = response.value;
    const person = people.find((p) => p.ids.paycom?.includes(avery.code));
    if (!person) return false;
    assert.match(person.name, /Avery/);
    return true;
  });

  // Collected again the same day, nobody's own record is read again: their positions are kept.
  // The first went on from the connection just made; this one connects again, which asks about
  // the first person listed, to check the function is on.
  const records = () =>
    api.answered.filter((request) => /^v1\/employee\/\w+$/.test(request)).sort();
  assert.deepEqual(records(), ['v1/employee/A001', 'v1/employee/A002', 'v1/employee/A003']);
  await collect('again');
  assert(api.answered.some((request) => request.includes('/punchhistory')));
  assert.deepEqual(records(), ['v1/employee/A001']);
  assert.deepEqual(await employees(), roster);

  // Once Paycom rounds the client's punches, its hours aren't those the punches make: nothing
  // is published from them, a shift now an hour longer included, and the hours there stay.
  avery.punches.at(-1)!.at = at('18:00');
  api.rounds = true;
  const rounded = await run('rounded');
  assert.deepEqual([rounded.status, rounded.error], ['failed', 'paycom_punches_rounded']);
  const kept = (await owner.get(`/api/dsp/timecards?date=${today}`)).value;
  assert.deepEqual(kept.rows, rows);
});
