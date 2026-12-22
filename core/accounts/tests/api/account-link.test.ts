import test from 'node:test';
import assert from 'node:assert/strict';
import { demo, fixture } from '../../../shell/tests/support/support.js';
import { step, totp } from '../support/authenticator.js';

type Event = { action: string; actorName: string; detail: string };
const MEMBER = 'member@dispatch.test';

/** The platform owner signed in, with the DSP its seeded member is one of, and another. */
async function linking(t: { after: (close: () => unknown) => void }) {
  const f = await fixture();
  t.after(f.close);
  const owner = await f.client();
  const dsps = (await owner.get('/api/platform/dsps')).value as { id: string; name: string }[];
  const named = (name: string) => dsps.find((dsp) => dsp.name === name)!.id;
  const link = (given: { password?: string; code?: string } = {}) =>
    owner.post('/api/auth/security/link/add', {
      dspId: named('Northline Logistics'),
      email: MEMBER,
      password: demo.password,
      ...given,
    });
  /** What the DSP's own log lists, the latest first. */
  const log = async (dsp: string) =>
    (await owner.get(`/api/platform/audit?dsp=${dsp}`)).value.events as Event[];
  return {
    f,
    owner,
    north: named('Northline Logistics'),
    summit: named('Summit Delivery'),
    link,
    log,
  };
}

test('a linked platform owner is their own account in its DSP, and the platform owner in every other', async (t) => {
  const { f, owner, north, summit, link, log } = await linking(t);
  assert.equal((await owner.get('/api/auth/security/link')).value, null);

  const wrong = await link({ password: 'not-the-password-at-all' });
  assert.deepEqual([wrong.status, wrong.value.error], [403, 'invalid_login']);
  assert.equal((await owner.get('/api/auth/security/link')).value, null);

  assert.equal((await link()).status, 200);
  const linked = (await owner.get('/api/auth/security/link')).value;
  assert.deepEqual(linked, {
    dspId: north,
    dspName: 'Northline Logistics',
    name: linked.name,
    email: MEMBER,
    role: linked.role,
  });
  assert.notEqual(linked.role, '');

  // There they act as that person, with the access a platform owner has.
  const theirs = await owner.select(north);
  assert.equal(theirs.acting.email, MEMBER);
  assert.equal(theirs.acting.platformOwner, false);
  assert.equal(theirs.role.id, 'platform_owner');
  const role = await owner.post('/api/dsp/roles', { name: 'Loaders', permissions: [] });
  assert.equal(role.status, 201);
  const events = await log(north);
  const made = events.find((event) => event.action === 'role.created')!;
  assert.equal(made.actorName, linked.name);
  // The visit is theirs too, and says whose access it had.
  const visit = events.find((event) => event.action === 'dsp.linked_view_opened')!;
  assert.equal(visit.actorName, linked.name);
  assert(!events.some((event) => event.action === 'dsp.owner_view_opened'));

  // Every other DSP knows them as before.
  const other = await owner.select(summit);
  assert.equal(other.acting.platformOwner, true);
  assert((await log(summit)).every((event) => event.actorName !== linked.name));

  // The account still signs in as itself.
  const member = await f.client(MEMBER);
  assert.equal((await member.get('/api/session')).status, 200);

  assert.equal((await owner.post('/api/auth/security/link/remove')).status, 200);
  assert.equal((await owner.get('/api/auth/security/link')).value, null);
  assert.equal((await owner.select(north)).acting.platformOwner, true);
});

test('an account with an authenticator app links only with its code, a wrong one counted against it', async (t) => {
  const { f, owner, link, north } = await linking(t);
  const member = await f.client(MEMBER);
  const setup = (await member.post('/api/auth/security/authenticator/register/start')).value;
  const enrolled = await member.post('/api/auth/security/authenticator/register/finish', {
    code: totp(setup.secret),
  });
  assert.equal(enrolled.status, 200);

  const without = await link();
  assert.deepEqual([without.status, without.value.error], [403, 'authenticator_code_required']);
  // A code the app never gives: one from far ahead.
  const wrong = await link({ code: totp(setup.secret, step() + 100) });
  assert.deepEqual([wrong.status, wrong.value.error], [403, 'invalid_authenticator_code']);
  const failures = f.database('data/platform/accounts.sqlite', (db) =>
    db
      .prepare(
        "SELECT count(*) n FROM audit WHERE action='account.second_factor_failed' AND member_id=?",
      )
      .get(member.session.user.id),
  ) as { n: number };
  assert.equal(failures.n, 1);
  assert.equal((await owner.get('/api/auth/security/link')).value, null);

  // Enrolling took this step's code, and each is taken once: the next one links.
  assert.equal((await link({ code: totp(setup.secret, step() + 1) })).status, 200);
  assert.equal((await owner.select(north)).acting.email, MEMBER);
});

test('linking is the platform owner’s alone, and asks who they are again long after signing in', async (t) => {
  const { f, owner, link } = await linking(t);
  const member = await f.client(MEMBER);
  const theirs = await member.post('/api/auth/security/link/add', {
    dspId: 'any',
    email: MEMBER,
    password: demo.password,
  });
  assert.deepEqual([theirs.status, theirs.value.error], [403, 'platform_owner_required']);
  assert.equal((await member.get('/api/auth/security/link')).status, 403);

  f.database('data/platform/accounts.sqlite', (db) =>
    db.prepare('UPDATE sessions SET created_at=0 WHERE user_id=?').run(owner.session.user.id),
  );
  const stale = await link();
  assert.deepEqual([stale.status, stale.value.error], [403, 'sign_in_again']);
  const unlink = await owner.post('/api/auth/security/link/remove');
  assert.deepEqual([unlink.status, unlink.value.error], [403, 'sign_in_again']);
});
