import test from 'node:test';
import assert from 'node:assert/strict';
import { createHmac } from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import { demo, fixture, until } from '../../../shell/tests/support/support.js';
import { capturedMail } from '../../../shell/tests/support/mail-support.js';

test('session revocation is account-scoped and cannot revoke another account', async (t) => {
  const f = await fixture();
  t.after(f.close);
  const first = await f.client();
  const second = await f.client();
  const member = await f.client('member@dispatch.test');
  const sessions = (await first.get('/api/auth/security/sessions')).value;
  assert.equal(sessions.length, 2);
  const other = sessions.find((s: { current: boolean }) => !s.current);
  assert.equal((await member.post(`/api/auth/security/sessions/${other.id}/revoke`)).status, 404);
  // Long after signing in, signing a session out asks for the password again first.
  f.database('data/platform/accounts.sqlite', (db) =>
    db.prepare('UPDATE sessions SET created_at=0 WHERE user_id=?').run(first.session.user.id),
  );
  for (const path of [`${other.id}/revoke`, 'revoke-others', 'revoke-all']) {
    const refused = await first.post(`/api/auth/security/sessions/${path}`);
    assert.deepEqual([refused.status, refused.value.error], [403, 'sign_in_again'], path);
  }
  assert.equal((await second.get('/api/session')).status, 200);
  const password = { password: demo.password };
  assert.equal((await first.post('/api/auth/security/reauthenticate', password)).status, 200);
  assert.equal((await first.post(`/api/auth/security/sessions/${other.id}/revoke`)).status, 200);
  assert.equal((await second.get('/api/session')).status, 401);
  assert.equal((await first.get('/api/session')).status, 200);
});

test('authenticator MFA gates new sessions, resists replay, and recovery can disable it', async (t) => {
  const f = await fixture();
  t.after(f.close);
  const owner = await f.client();
  const other = await f.client();
  // Keep an older release's credential present: rollout requires an explicit new enrollment and
  // must never silently turn MFA on from retired state.
  f.database('data/platform/accounts.sqlite', (db) =>
    db.exec(`
    INSERT INTO passkeys(id,user_id,credential,name,created_at)
    SELECT 'legacy-' || id,id,'{}','Old security key',0 FROM users WHERE email='owner@dispatch.test';
  `),
  );
  assert.deepEqual((await owner.get('/api/auth/security/status')).value, {
    enrolled: false,
    required: false,
    verified: false,
    recent: false,
    passkeyCount: 0,
    authenticator: false,
  });
  assert.deepEqual((await owner.get('/api/auth/security/passkeys')).value, []);

  const setup = (await owner.post('/api/auth/security/authenticator/register/start')).value as {
    secret: string;
    qrCode: string;
  };
  assert.match(setup.secret, /^[A-Z2-7]{32}$/);
  assert.match(setup.qrCode, /^data:image\/svg\+xml;base64,/);
  const enrollmentCode = authenticatorCode(setup.secret);
  delete owner.headers['x-dispatch-recovery-code-format'];
  const staleEnrollment = await owner.post('/api/auth/security/authenticator/register/finish', {
    code: enrollmentCode,
  });
  assert.equal(staleEnrollment.status, 409);
  assert.equal(staleEnrollment.value.error, 'browser_update_required');
  assert.equal((await owner.get('/api/auth/security/status')).value.enrolled, false);
  owner.headers['x-dispatch-recovery-code-format'] = 'grouped-v1';
  const finished = await owner.post('/api/auth/security/authenticator/register/finish', {
    code: enrollmentCode,
  });
  assert.equal(finished.status, 200);
  assert.equal(finished.value.codes.length, 10);
  assert.equal(new Set(finished.value.codes).size, 10);
  for (const code of finished.value.codes)
    assert.match(code, /^[A-Za-z0-9_.]{4}(?:-[A-Za-z0-9_.]{4}){3}$/);
  const storage = f.database('data/platform/accounts.sqlite', (db) => ({
    app: db.prepare('SELECT secret,last_counter FROM authenticator_apps').get() as {
      secret: string;
      last_counter: number;
    },
    recovery: db.prepare('SELECT hash FROM recovery_codes').all() as { hash: string }[],
  }));
  assert(!storage.app.secret.includes(setup.secret));
  assert(Math.abs(storage.app.last_counter - Math.floor(Date.now() / 30_000)) <= 1);
  assert.equal(storage.recovery.length, 10);
  for (const code of finished.value.codes)
    assert(!storage.recovery.some((row) => row.hash === code || row.hash.includes(code)));
  delete owner.headers['x-dispatch-recovery-code-format'];
  const staleReplacement = await owner.post('/api/auth/security/recovery-codes');
  assert.equal(staleReplacement.status, 409);
  assert.equal(staleReplacement.value.error, 'browser_update_required');
  assert.equal(
    f.database(
      'data/platform/accounts.sqlite',
      (db) => (db.prepare('SELECT count(*) n FROM recovery_codes').get() as { n: number }).n,
    ),
    10,
  );
  owner.headers['x-dispatch-recovery-code-format'] = 'grouped-v1';
  assert.equal((await other.get('/api/session')).status, 401, 'enrollment revokes other sessions');

  const gated = await f.client();
  assert.equal(gated.session.security.required, true);
  assert.equal(gated.session.security.verified, false);
  assert.deepEqual(gated.session.dsps, []);
  assert.equal((await gated.get('/api/platform/dsps')).status, 403);
  // Holding only the password, it can't sign the account out anywhere else either.
  for (const path of ['revoke-others', 'revoke-all']) {
    const refused = await gated.post(`/api/auth/security/sessions/${path}`);
    assert.deepEqual([refused.status, refused.value.error], [403, 'mfa_required'], path);
  }
  assert.equal((await owner.get('/api/session')).status, 200);
  // A code can be accepted one window ahead for clock skew. Once used, its counter is rejected.
  const code = authenticatorCode(setup.secret, Math.floor(Date.now() / 30_000) + 1);
  assert.equal((await gated.post('/api/auth/security/authenticator/verify', { code })).status, 200);
  assert.equal((await gated.post('/api/auth/security/authenticator/verify', { code })).status, 403);
  const verified = await gated.get('/api/session');
  assert.equal(verified.value.security.verified, true);
  assert(verified.value.dsps.length > 0);

  const recovering = await f.client();
  assert.equal(
    (
      await recovering.post('/api/auth/security/recover', {
        code: finished.value.codes[0],
      })
    ).status,
    200,
  );
  assert.equal((await gated.get('/api/session')).status, 401, 'recovery revokes other sessions');
  assert.equal(
    (
      await recovering.post('/api/auth/security/recover', {
        code: finished.value.codes[0],
      })
    ).status,
    403,
  );
  assert.equal((await recovering.post('/api/auth/security/authenticator/remove')).status, 200);
  const disabled = await recovering.get('/api/session');
  assert.equal(disabled.value.security.enrolled, false);
  assert.equal(disabled.value.security.required, false);
  assert.equal(
    f.database(
      'data/platform/accounts.sqlite',
      (db) => (db.prepare('SELECT count(*) n FROM recovery_codes').get() as { n: number }).n,
    ),
    0,
  );
  // The code used again and the recovery code used again are each in the audit log, as refused.
  assert.deepEqual(
    f.database('data/platform/accounts.sqlite', (db) =>
      db
        .prepare("SELECT detail FROM audit WHERE action='account.second_factor_failed' ORDER BY id")
        .all()
        .map((row) => (row as { detail: string }).detail),
    ),
    ['authenticator', 'recovery code'],
  );
  // Each change to the account's second factors is emailed to its owner, with the way back in.
  for (const subject of [
    'An authenticator app was added to your Dispatch account',
    'A recovery code was used on your Dispatch account',
    'An authenticator app was removed from your Dispatch account',
  ]) {
    const told = await capturedMail(f.root, demo.email, undefined, {
      subject: `[Dispatch Dev] ${subject}`,
    });
    assert.match(told.html, /href="[^"]+\/#forgot"[^>]*>Reset password<\/a>/);
  }
});

test('an account hears of a sign-in from a browser it has not signed in from, and of a new password', async (t) => {
  const f = await fixture();
  t.after(f.close);
  const signIn = async (browser?: string) => {
    const answer = await f.request(
      '/api/auth/login',
      { email: demo.email, password: demo.password },
      browser ? { cookie: browser } : {},
    );
    assert.equal(answer.status, 200, answer.body);
    const kept = answer.headers.getSetCookie().find((c) => c.startsWith('dispatch_browser='));
    return kept!.split(';')[0]!;
  };
  // Its first sign-in since there were notices is no news; the browser it used is then known.
  const known = await signIn();
  await signIn(known);
  await signIn();
  const notice = await capturedMail(f.root, demo.email, undefined, {
    subject: '[Dispatch Dev] New sign-in to your Dispatch account',
  });
  assert.match(notice.text, /If it wasn't, reset your password now\./);

  const owner = await f.client();
  const changed = await owner.post('/api/auth/password', {
    currentPassword: demo.password,
    password: 'Replacement-password!',
  });
  assert.equal(changed.status, 200);
  await capturedMail(f.root, demo.email, undefined, {
    subject: '[Dispatch Dev] Your Dispatch password was changed',
  });
  // Told of the two browsers it hadn't signed in from, and of no other.
  const told = () => subjects(f.root, '[Dispatch Dev] New sign-in to your Dispatch account');
  await until(async () => told() >= 2);
  assert.equal(told(), 2);
});

test('twenty wrong second-factor codes in a day lock the account until its password is reset', async (t) => {
  const f = await fixture();
  t.after(f.close);
  const owner = await f.client();
  const setup = (await owner.post('/api/auth/security/authenticator/register/start')).value;
  const finished = await owner.post('/api/auth/security/authenticator/register/finish', {
    code: authenticatorCode(setup.secret),
  });
  assert.equal(finished.status, 200);
  const gated = await f.client();
  const now = Math.floor(Date.now() / 30_000);
  const wrong = (tried: number) => authenticatorCode(setup.secret, now + 100 + tried);
  for (let tried = 0; tried < 20; tried += 1) {
    // A right code in another session leaves the day's count of wrong ones as it was.
    if (tried === 10)
      assert.equal(
        (
          await owner.post('/api/auth/security/authenticator/verify', {
            code: authenticatorCode(setup.secret, now + 1),
          })
        ).status,
        200,
      );
    // Past the per-minute limit on codes, the day's count of wrong ones is what stops a guess.
    f.database('data/platform/accounts.sqlite', (db) =>
      db.prepare("DELETE FROM throttle WHERE namespace='totp'").run(),
    );
    const answer = await gated.post('/api/auth/security/authenticator/verify', {
      code: wrong(tried),
    });
    if (tried < 19) assert.equal(answer.status, 403, `wrong code ${tried + 1}`);
    else assert.deepEqual([answer.status, answer.value.error], [401, 'sign_in_locked']);
  }
  assert.equal((await owner.get('/api/session')).status, 401);
  const refused = await f.request('/api/auth/login', {
    email: demo.email,
    password: demo.password,
  });
  assert.equal(refused.status, 401);
  const locked = await capturedMail(f.root, demo.email, undefined, {
    subject: '[Dispatch Dev] Your Dispatch account is locked',
  });
  assert.match(locked.text, /Reset your password to sign in again\./);

  assert.equal((await f.request('/api/auth/forgot-password', { email: demo.email })).status, 202);
  const reset = await capturedMail(f.root, demo.email, undefined, {
    subject: '[Dispatch Dev] Reset your Dispatch password',
  });
  const token = /token=([A-Za-z0-9_-]{43})/.exec(reset.text)![1];
  assert.equal(
    (await f.request('/api/auth/reset-password', { token, password: 'Replacement-password!' }))
      .status,
    200,
  );
  await f.client(demo.email, 'Replacement-password!');
});

/** How many captured emails have `subject`. */
function subjects(root: string, subject: string) {
  const directory = path.join(root, 'data/platform/development-mail');
  return fs
    .readdirSync(directory)
    .filter((name) => name.endsWith('.json'))
    .filter(
      (name) => JSON.parse(fs.readFileSync(path.join(directory, name), 'utf8')).subject === subject,
    ).length;
}

function authenticatorCode(secret: string, counter = Math.floor(Date.now() / 30_000)) {
  const alphabet = 'ABCDEFGHIJKLMNOPQRSTUVWXYZ234567';
  let buffer = 0;
  let bits = 0;
  const key: number[] = [];
  for (const character of secret) {
    buffer = (buffer << 5) | alphabet.indexOf(character);
    bits += 5;
    if (bits >= 8) {
      bits -= 8;
      key.push((buffer >>> bits) & 0xff);
      buffer &= (1 << bits) - 1;
    }
  }
  const message = Buffer.alloc(8);
  message.writeBigUInt64BE(BigInt(counter));
  const digest = createHmac('sha1', Buffer.from(key)).update(message).digest();
  const offset = digest[19]! & 0x0f;
  const value =
    (((digest[offset]! & 0x7f) << 24) |
      (digest[offset + 1]! << 16) |
      (digest[offset + 2]! << 8) |
      digest[offset + 3]!) >>>
    0;
  return String(value % 1_000_000).padStart(6, '0');
}
