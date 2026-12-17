import test from 'node:test';
import assert from 'node:assert/strict';
import { fixture, until } from '../../../core/shell/tests/support/support.js';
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
  assert.deepEqual(
    history.texts.map((t: { name: string }) => t.name),
    [first.name],
  );
  assert.match(history.texts[0].body, /^Updated /);
  assert.equal((await run([first.code], fresh.revision)).status, 409);
  assert.equal((await owner.post(path + '/prepare', {})).status, 409);
});
