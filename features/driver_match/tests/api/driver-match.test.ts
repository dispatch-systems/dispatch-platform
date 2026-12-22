import test from 'node:test';
import assert from 'node:assert/strict';
import { fixture } from '../../../../core/shell/tests/support/support.js';
import type { DriverMatch, Person, PersonDetails } from '../../api/index.js';
import { seedDriverMatch } from '../support/driver-match.js';

test('Driver Match answers only to its own permission, and its decisions to their shape', async (t) => {
  const f = await fixture();
  t.after(f.close);
  const north = await seedDriverMatch(f);
  const member = await f.client('member@dispatch.test');
  await member.select(north.id);
  // A member's role holds no Driver Match permission.
  assert.equal((await member.get('/api/dsp/driver-match')).status, 403);
  assert.equal((await member.get('/api/dsp/driver-match/counts')).status, 403);
  assert.equal((await member.get('/api/dsp/driver-match/left')).status, 403);
  // The owner in two tabs, one on each DSP: opening a DSP clears every kept read, so both are
  // open before anything is read.
  const owner = await f.client();
  const other = await f.client();
  const summit = owner.session.dsps.find((d: { name: string }) => d.name === 'Summit Delivery');
  await owner.select(north.id);
  await other.select(summit.id);
  const result: DriverMatch = await owner.read('/api/dsp/driver-match');
  // The sidebar counts the questions the page asks, without the roster. The count kept for
  // Northline's managers is Northline's alone: Summit, whose data names nobody, has none.
  const counts = '/api/dsp/driver-match/counts';
  assert.deepEqual(await owner.read(counts), { questions: result.questions.length });
  assert.deepEqual(await other.read(counts), { questions: 0 });
  const [first, second] = result.people;
  const details = await owner.get(`/api/dsp/driver-match/people/${first!.code}`);
  assert.equal(details.status, 200, details.body);
  assert.equal((details.value as PersonDetails).person.code, first!.code);
  // A code written as codes are, which nobody holds.
  assert.equal((await owner.get('/api/dsp/driver-match/people/ZZZZZZ')).status, 404);
  // A decision answers with nothing: the page reads itself again, and the count with it.
  const pair = result.questions.find((question) => question.kind === 'pair')!;
  const apart = await owner.post('/api/dsp/driver-match/apart', {
    code: pair.person,
    other: pair.candidate,
  });
  assert.deepEqual([apart.status, apart.value], [200, { ok: true }]);
  assert.deepEqual(await owner.read(counts), { questions: result.questions.length - 1 });
  for (const body of [
    { code: first!.code, into: first!.code },
    { code: 'short', into: second!.code },
    { code: first!.code, into: second!.code, extra: true },
  ])
    assert.equal((await owner.post('/api/dsp/driver-match/merge', body)).status, 400);
  assert.equal(
    (await owner.post('/api/dsp/driver-match/split', { code: first!.code, source: 'x', id: 'y' }))
      .status,
    400,
  );
  // A role given is a title or one the sources may get wrong, and every feature asking the
  // directory sees it at once.
  const here = result.people.find((person) => person.role !== 'former')!;
  const directory = `/api/dsp/people/${here.code}`;
  const before = await owner.read(directory);
  assert.equal(before.title, null);
  const give = (body: object) => owner.post('/api/dsp/driver-match/role', body);
  for (const body of [
    { code: here.code, role: 'boss' },
    { code: here.code, role: 'office' },
    { code: here.code },
    { code: 'short', role: 'owner' },
    { code: here.code, role: 'owner', extra: true },
  ])
    assert.equal((await give(body)).status, 400);
  assert.deepEqual((await give({ code: here.code, role: 'dispatch' })).value, { ok: true });
  const titled = await owner.read(directory);
  assert.deepEqual([titled.role, titled.title], ['office', 'dispatch']);
  await give({ code: here.code, role: 'offboarded' });
  const offboarded = await owner.read(directory);
  assert.deepEqual([offboarded.role, offboarded.title], ['offboarded', null]);
  // Whoever left is read apart from the page, which counts them.
  const { people, left }: DriverMatch = await owner.read('/api/dsp/driver-match');
  const gone: Person[] = await owner.read('/api/dsp/driver-match/left');
  assert(!people.some((person) => person.code === here.code));
  assert(gone.some((person) => person.code === here.code));
  assert.equal(left.offboarded, gone.filter((person) => person.role === 'offboarded').length);
  await give({ code: here.code, role: null });
  assert.equal((await owner.read(directory)).role, before.role);
});

test("a login is someone's in the directory, and no member or Driver Match page reads its sign-in address", async (t) => {
  const f = await fixture();
  t.after(f.close);
  const north = await seedDriverMatch(f);
  const address = 'member@dispatch.test';
  // Every member reads the directory; the login is someone's there, without its address.
  const member = await f.client(address);
  await member.select(north.id);
  const people: { ids: Record<string, string[]> }[] = await member.read('/api/dsp/people');
  assert(people.some((person) => (person.ids.dispatch ?? []).length > 0));
  assert(!JSON.stringify(people).includes(address));
  // Nor does Driver Match's page show it to those who manage it.
  const owner = await f.client();
  await owner.select(north.id);
  for (const read of ['/api/dsp/driver-match', '/api/dsp/driver-match/left'])
    assert(!JSON.stringify(await owner.read(read)).includes(address));
});
