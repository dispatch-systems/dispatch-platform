import test from 'node:test';
import assert from 'node:assert/strict';
import type {
  CategoryInput,
  ConductOverview,
  ConductSaved,
  WriteupInput,
} from '../../api/index.js';
import { demo, fixture } from '../../../../core/shell/tests/support/support.js';

const route = '/api/dsp/conduct';

async function setup() {
  const f = await fixture();
  const owner = await f.client();
  const north = owner.session.dsps.find((d: { name: string }) => d.name === 'Northline Logistics');
  await owner.select(north.id);
  return { f, owner, north };
}

test('a writeup is written up for someone, suggests the next tier, and locks once signed until deleted', async (t) => {
  const { f, owner, north } = await setup();
  t.after(f.close);
  const read = await owner.get(route);
  assert.equal(read.status, 200, read.body);
  const overview: ConductOverview = read.value;
  assert.deepEqual(
    overview.categories.map((c) => c.name),
    [
      'Safety',
      'Excessive Tardies',
      'Unexcused Absences',
      'Late Callout',
      'Breaks',
      'Timecard Punches',
      'Pre-trip & Fuel',
      'Vehicle Damage',
      'POD',
      'CDF',
      'Uniform',
      'OODT',
    ],
  );
  // Each starts at Verbal and reduces a tier every six months.
  for (const category of overview.categories) {
    assert.equal(category.startTier, 'verbal', category.name);
    assert.deepEqual(category.stepDown, { kind: 'reduce', after: 6, unit: 'months' });
  }
  // The demo's writeups stand as they are, beside those of someone it hasn't written up.
  const person = overview.people.find(
    (p) => !p.left && !overview.drivers.some((d) => d.person === p.code),
  )!;
  assert(person, 'the demo DSP has someone to write up');
  const others = <T extends { person: string }>(list: T[]) =>
    list.filter((x) => x.person !== person.code);
  const theirs = <T extends { person: string }>(list: T[]) =>
    list.filter((x) => x.person === person.code);
  const tardies = overview.categories.find((c) => c.id === 'tardies')!;
  const input: WriteupInput = {
    person: person.code,
    category: tardies.id,
    tier: 'verbal',
    finalKind: null,
    suspension: null,
    writtenOn: overview.today,
    statement: 'DA was late on three days.',
    prior: tardies.prior,
    plan: tardies.plan,
    investigationAdded: false,
  };

  const written = await owner.post(`${route}/writeups`, input);
  assert.equal(written.status, 201, written.body);
  const saved: ConductSaved = written.value;
  assert.equal(saved.writeup.personName, person.name);
  // A platform owner wrote it, whom the DSP knows as Platform support.
  assert.equal(saved.writeup.supervisorName, 'Platform support');
  const { standings } = (await owner.get(route)).value as ConductOverview;
  assert.deepEqual(others(standings), overview.standings);
  assert.deepEqual(
    theirs(standings).map((s) => [s.person, s.categoryId, s.tier, s.stepsDownTo]),
    [[person.code, 'tardies', 'verbal', null]],
  );
  assert(theirs(standings)[0]!.stepsDownOn! > overview.today);

  // A suspension is only a final's, and a final with one says how long.
  for (const bad of [
    { ...input, finalKind: 'suspension', suspension: '1 day' },
    { ...input, tier: 'final', finalKind: 'suspension', suspension: null },
    { ...input, investigationAdded: true },
    { ...input, person: 'nobody' },
  ]) {
    assert.notEqual((await owner.post(`${route}/writeups`, bad)).status, 201, JSON.stringify(bad));
  }

  // Signed with a photo of the paper, which the page sends as its own body.
  const id = saved.writeup.id;
  const copied = await fetch(
    `${f.env.DISPATCH_ORIGIN}${route}/writeups/${id}/copy?revision=${saved.writeup.revision}`,
    {
      method: 'POST',
      headers: {
        ...owner.headers,
        origin: f.env.DISPATCH_ORIGIN!,
        'content-type': 'application/octet-stream',
      },
      body: new Uint8Array([0xff, 0xd8, 0xff, 0xdb]),
    },
  );
  assert.equal(copied.status, 200, await copied.text());
  const signed = await owner.post(`${route}/writeups/${id}/sign`, {
    signedOn: overview.today,
    revision: saved.writeup.revision + 1,
  });
  assert.equal(signed.status, 200, signed.body);
  const after: ConductSaved = signed.value;
  assert.equal(after.writeup.signedOn, overview.today);
  const changed = await owner.post(`${route}/writeups/${id}`, {
    ...input,
    revision: after.writeup.revision,
  });
  assert.equal(changed.status, 409);
  assert.equal(changed.value.error, 'conduct_writeup_signed');

  // Their totals count what waits to be signed, and name their categories in the DSP's order.
  const pending: WriteupInput = {
    ...input,
    category: 'safety',
    tier: 'final',
    finalKind: 'investigation',
    plan: 'Review safety procedures. Investigation pending.',
    investigationAdded: true,
  };
  const safety = await owner.post(`${route}/writeups`, pending);
  assert.equal(safety.status, 201, safety.body);
  const driver = ((await owner.get(route)).value as ConductOverview).drivers.find(
    (d) => d.person === person.code,
  );
  assert.deepEqual(
    [driver?.count, driver?.awaitingSignature, driver?.categories],
    [2, 1, ['safety', 'tardies']],
  );

  // Signed, it's still deleted by whoever manages Conduct, and no longer counts.
  const deleted = await owner.post(`${route}/writeups/${id}/delete`, {
    revision: after.writeup.revision,
  });
  assert.equal(deleted.status, 200, deleted.body);
  assert.equal((await owner.get(`${route}/writeups/${id}`)).status, 404);
  const { drivers } = deleted.value as ConductOverview;
  assert.deepEqual(others(drivers), overview.drivers);
  assert.deepEqual(
    theirs(drivers).map((d) => [d.person, d.count, d.categories]),
    [[person.code, 1, ['safety']]],
  );

  // Only the writer knows how the same wording got there. Older clients send no flag.
  const waiting = (safety.value as ConductSaved).writeup;
  const detail = `${route}/writeups/${waiting.id}`;
  assert.equal((await owner.get(detail)).value.investigationAdded, true);
  const manual = await owner.post(detail, {
    ...pending,
    investigationAdded: undefined,
    revision: waiting.revision,
  });
  assert.equal(manual.status, 200, manual.body);
  const reopened = await owner.get(detail);
  assert.equal(reopened.status, 200, reopened.body);
  assert.equal(reopened.value.investigationAdded, false);

  // Another DSP knows nothing of what's left.
  const other = owner.session.dsps.find((d: { id: string }) => d.id !== north.id);
  await owner.select(other.id);
  assert.equal((await owner.get(detail)).status, 404);
});

test('Conduct answers only those whose role grants it, and categories only those who manage it', async (t) => {
  const { f, north } = await setup();
  t.after(f.close);
  // No default role holds conduct.use, so a member is refused until a role grants it.
  const member = await f.client(demo.member);
  await member.select(north.id);
  assert.equal((await member.get(route)).status, 403);
  assert.equal((await member.post(`${route}/categories/pod/retire`, {})).status, 403);
});

test('a category reduces or resets as its manager sets it, or never', async (t) => {
  const { f, owner } = await setup();
  t.after(f.close);
  const overview: ConductOverview = (await owner.get(route)).value;
  const pod = overview.categories.find((c) => c.id === 'pod')!;
  const input: CategoryInput = {
    name: pod.name,
    startTier: 'written',
    stepDown: { kind: 'reset', after: 2, unit: 'weeks' },
    statement: pod.statement,
    prior: pod.prior,
    plan: pod.plan,
    revision: pod.revision,
  };
  for (const stepDown of [
    { kind: 'reduce', after: 0, unit: 'days' },
    { kind: 'drop', after: 1, unit: 'days' },
    { kind: 'reset', after: 1, unit: 'years' },
    { kind: 'reset', after: 1 },
  ]) {
    const refused = await owner.post(`${route}/categories/pod`, { ...input, stepDown });
    assert.equal(refused.status, 400, JSON.stringify(stepDown));
  }
  const changed = await owner.post(`${route}/categories/pod`, input);
  assert.equal(changed.status, 200, changed.body);
  const kept = (changed.value as ConductOverview).categories.find((c) => c.id === 'pod')!;
  assert.equal(kept.startTier, 'written');
  assert.deepEqual(kept.stepDown, { kind: 'reset', after: 2, unit: 'weeks' });

  const never = await owner.post(`${route}/categories/pod`, {
    ...input,
    stepDown: null,
    revision: kept.revision,
  });
  assert.equal(never.status, 200, never.body);
  const neverKept = (never.value as ConductOverview).categories.find((c) => c.id === 'pod')!;
  assert.equal(neverKept.stepDown, null);
});
