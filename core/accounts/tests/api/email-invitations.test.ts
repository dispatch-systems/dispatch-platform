import test from 'node:test';
import assert from 'node:assert/strict';
import http from 'node:http';
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { fixture, prepare, until } from '../../../shell/tests/support/support.js';
import worker from '../../../../services/cloudflare-mail/worker.js';
import type { Env } from '../../../../services/cloudflare-mail/worker-configuration.js';

const token = 'synthetic-worker-secret-for-invite-tests';

test('Cloudflare outbox sends HTML, retries failure and clears encrypted mail after acceptance', async (t) => {
  const received: { headers: http.IncomingHttpHeaders; message: any }[] = [];
  let rejectMail = true;
  const server = http.createServer(async (req, res) => {
    let body = '';
    for await (const chunk of req) body += chunk;
    received.push({ headers: req.headers, message: JSON.parse(body) });
    res.writeHead(rejectMail ? 502 : 200, { 'content-type': 'application/json' });
    res.end(JSON.stringify(rejectMail ? { error: 'email_delivery_failed' } : { ok: true }));
  });
  await new Promise<void>((resolve) => server.listen(0, '127.0.0.1', resolve));
  t.after(() => new Promise<void>((resolve) => server.close(() => resolve())));
  const endpoint = `http://127.0.0.1:${(server.address() as { port: number }).port}/send`;
  const f = await fixture({
    seed: false,
    env: {
      DISPATCH_DEV_MAIL_MODE: 'cloudflare',
      DISPATCH_DEV_MAIL_WORKER_URL: endpoint,
      DISPATCH_DEV_MAIL_WORKER_TOKEN: token,
    },
  });
  t.after(f.close);
  const owner = await f.client();
  assert.equal(
    (await owner.post('/api/platform/dsps', { ownerEmail: 'delivery@dispatch.test' })).status,
    201,
  );
  const row = () =>
    f.database('data/platform/accounts.sqlite', (db) => db.prepare('SELECT * FROM outbox').get())!;
  await until(async () => row().attempts === 1);
  assert.equal(row().status, 'pending');
  const waiting = (await owner.get('/api/platform/health')).value.mail;
  assert.equal(waiting.pending, 1);
  assert.equal(waiting.failed, 0);
  assert.equal(waiting.lastError, 'email_http_502');
  assert(waiting.oldestPendingAgeMs >= 0);
  assert(waiting.lastAttemptAt);
  assert.equal(waiting.lastSuccessAt, null);
  assert(row().encrypted_message);
  assert.equal(received[0]!.headers.authorization, `Bearer ${token}`);
  assert.equal(received[0]!.message.origin, f.env.DISPATCH_ORIGIN);
  assert.match(received[0]!.message.html, /Start DSP onboarding/);
  assert.equal(fs.existsSync(path.join(f.root, 'data/platform/development-mail')), false);
  rejectMail = false;
  f.database('data/platform/accounts.sqlite', (db) =>
    db.prepare('UPDATE outbox SET available_at=0').run(),
  );
  await until(async () => row().status === 'sent');
  assert.equal(row().encrypted_message, '');
  const delivered = (await owner.get('/api/platform/health')).value.mail;
  assert.equal(delivered.pending, 0);
  assert.equal(delivered.lastError, null);
  assert(delivered.lastSuccessAt);
  assert.equal(delivered.oldestPendingAgeMs, null);
  assert.equal((await f.request('/api/platform/health')).status, 401);
  assert.equal(f.logs().includes(token), false);
  assert.equal(f.logs().includes('delivery@dispatch.test'), false);
  // A terminal failure stays visible after restarting the core.
  rejectMail = true;
  await owner.post('/api/platform/dsps', { ownerEmail: 'failed@dispatch.test' });
  // Queued mail goes out at once: exhaust its attempts only after the first one is recorded,
  // so the edit cannot race a delivery in flight.
  const pending = () =>
    f.database('data/platform/accounts.sqlite', (db) =>
      db.prepare("SELECT attempts FROM outbox WHERE status='pending'").get(),
    ) as { attempts: number } | undefined;
  await until(async () => pending()?.attempts === 1);
  f.database('data/platform/accounts.sqlite', (db) =>
    db.prepare("UPDATE outbox SET attempts=4,available_at=0 WHERE status='pending'").run(),
  );
  await until(async () => (await owner.read('/api/platform/health')).mail.failed === 1);
  await f.stop();
  await f.start();
  const failure = (await owner.get('/api/platform/health')).value.mail;
  assert.equal(failure.failed, 1);
  assert.equal(failure.lastError, 'email_http_502');
  assert(failure.lastSuccessAt);
});

test('incomplete or unsafe mail configuration is rejected without disclosing it', async (t) => {
  const f = await prepare(false);
  t.after(f.cleanup);
  const status = (env: NodeJS.ProcessEnv) =>
    spawnSync(f.binary, ['status'], { env: { ...f.env, ...env }, encoding: 'utf8' });
  const accepted = (env: NodeJS.ProcessEnv) => {
    const result = status(env);
    assert.equal(result.status, 0, result.stderr);
  };
  const refused = (env: NodeJS.ProcessEnv, code: string) => {
    const result = status(env);
    const output = `${result.stdout}${result.stderr}`;
    assert.notEqual(result.status, 0, JSON.stringify(env));
    assert(output.includes(code), `${JSON.stringify(env)}: ${output}`);
    assert(!output.includes('private-'), output);
  };
  const deployed = {
    NODE_ENV: 'production',
    DISPATCH_PROVIDER_MODE: 'native',
    DISPATCH_ORIGIN: 'https://admin.dispatch.example',
    DISPATCH_INVITE_ORIGIN: 'https://invite.dispatch.example',
    DISPATCH_DSP_ORIGIN: 'https://{code}.dispatch.example',
  };

  refused({ DISPATCH_DEV_MAIL_MODE: 'typo' }, 'invalid_mail_mode');
  refused({ ...deployed, DISPATCH_DEV_MAIL_MODE: 'capture' }, 'mail_capture_requires_development');
  // A blank mode is unset: a deployed server, which may not capture mail, starts with it off.
  accepted({ ...deployed, DISPATCH_DEV_MAIL_MODE: ' ' });

  const worker = {
    DISPATCH_DEV_MAIL_MODE: 'cloudflare',
    DISPATCH_DEV_MAIL_WORKER_URL: 'https://mail.example/send',
    DISPATCH_DEV_MAIL_WORKER_TOKEN: 'private-'.padEnd(32, 'x'),
  };
  const local = { ...worker, DISPATCH_DEV_MAIL_WORKER_URL: 'http://127.0.0.1:8787/send' };
  accepted({ ...deployed, ...worker });
  accepted(local);
  refused({ ...deployed, ...local }, 'mail_configuration_required');
  for (const change of [
    { DISPATCH_DEV_MAIL_WORKER_URL: undefined },
    { DISPATCH_DEV_MAIL_WORKER_URL: 'private-address' },
    { DISPATCH_DEV_MAIL_WORKER_URL: 'http://mail.example/send' },
    { DISPATCH_DEV_MAIL_WORKER_URL: 'https://private-user@mail.example/send' },
    { DISPATCH_DEV_MAIL_WORKER_URL: 'https://:private-password@mail.example/send' },
    { DISPATCH_DEV_MAIL_WORKER_URL: 'https://mail.example/send?key=private-key' },
    { DISPATCH_DEV_MAIL_WORKER_URL: 'https://mail.example/send#private-key' },
    { DISPATCH_DEV_MAIL_WORKER_TOKEN: undefined },
    { DISPATCH_DEV_MAIL_WORKER_TOKEN: 'private-'.padEnd(31, 'x') },
  ])
    refused({ ...worker, ...change }, 'mail_configuration_required');

  const smtp = {
    DISPATCH_DEV_MAIL_MODE: 'smtp',
    DISPATCH_DEV_SMTP_URL: 'smtps://sender:private-password@relay.example',
    DISPATCH_DEV_MAIL_FROM: 'sender@example.test',
  };
  accepted({ ...deployed, ...smtp });
  for (const change of [
    { DISPATCH_DEV_SMTP_URL: undefined },
    { DISPATCH_DEV_SMTP_URL: 'private-address' },
    { DISPATCH_DEV_SMTP_URL: 'smtp://private-password@relay.example' },
    { DISPATCH_DEV_MAIL_FROM: undefined },
    { DISPATCH_DEV_MAIL_FROM: ' ' },
  ])
    refused({ ...smtp, ...change }, 'mail_configuration_required');
});

test('Cloudflare Worker requires the private secret and matching environment before sending', async () => {
  const sent: unknown[] = [];
  const env: Env = {
    DISPATCH_ENVIRONMENT: 'preview',
    DISPATCH_ORIGIN: 'https://dev.dispatch.test',
    MAIL_FROM: 'no-reply@dev.dispatch.test',
    REPLIES_FROM: 'contact@dev.dispatch.test',
    REPLIES_FORWARD_TO: 'inbox@example.test',
    MAIL_TOKEN: token,
    REPLIES_SECRET: 'synthetic-replies-secret-for-invite-tests',
    EMAIL: {
      send: async (message) => {
        sent.push(message);
        return { messageId: 'synthetic-id' };
      },
    },
  };
  const message = {
    to: 'recipient@example.com',
    subject: '[Dispatch Dev] Set up your DSP',
    text: 'Open Dev onboarding',
    html: '<a>Start DSP onboarding</a>',
    environment: 'preview',
    origin: env.DISPATCH_ORIGIN,
  };
  const send = (body: unknown = message, secret = token) =>
    worker.fetch(
      new Request('https://mail.example/send', {
        method: 'POST',
        headers: { authorization: `Bearer ${secret}`, 'content-type': 'application/json' },
        body: JSON.stringify(body),
      }),
      env,
    );
  assert.equal((await send(message, 'wrong')).status, 401);
  assert.equal((await send({ ...message, environment: 'production' })).status, 403);
  assert.equal((await send({ ...message, origin: 'https://dispatch.test' })).status, 403);
  assert.equal(
    (await send({ ...message, to: ['one@example.com', 'two@example.com'] })).status,
    400,
  );
  // A message that names where it comes from is an owner's own, from the address replies are
  // given, answered there with a request's token, and naming at most the email it answers.
  const own = {
    ...message,
    from: env.REPLIES_FROM,
    replyTo: 'contact+3f9a0c51d27b48e6a1f0@dev.dispatch.test',
  };
  const answered = { 'In-Reply-To': '<answer@example.com>', References: '<answer@example.com>' };
  for (const refused of [
    { ...message, from: 'spoof@example.com' },
    { ...own, from: env.MAIL_FROM },
    { ...own, replyTo: 'someone@example.com' },
    { ...own, replyTo: env.REPLIES_FROM },
    { ...own, headers: { ...answered, Bcc: 'someone@example.com' } },
    { ...own, headers: { 'In-Reply-To': 'answer@example.com\r\nBcc: someone@example.com' } },
    // It comes from who wrote it by a name on one line, of at most 100 characters; an automated
    // one names nobody.
    { ...message, fromName: 'Morgan R at DSPDispatch' },
    { ...own, fromName: '' },
    { ...own, fromName: 'D'.repeat(101) },
    { ...own, fromName: 'Morgan R\r\nBcc: someone@example.com' },
    { ...own, fromName: 'Morgan\u2028R' },
    { ...own, fromName: 'Morgan\u0007R' },
    { ...own, fromName: 42 },
  ])
    assert.equal((await send(refused)).status, 400);
  assert.equal(sent.length, 0);
  assert.equal((await send()).status, 200);
  assert.equal((await send({ ...own, headers: answered })).status, 200);
  // Named, it comes from that name; with none, as from a platform older than the Worker, from the
  // product alone.
  assert.equal((await send({ ...own, fromName: 'Morgan R at DSPDispatch' })).status, 200);
  assert.deepEqual(sent, [
    {
      from: { name: 'Dispatch', email: env.MAIL_FROM },
      to: message.to,
      subject: message.subject,
      text: message.text,
      html: message.html,
    },
    {
      from: { name: 'DSPDispatch', email: env.REPLIES_FROM },
      replyTo: own.replyTo,
      headers: answered,
      to: message.to,
      subject: message.subject,
      text: message.text,
      html: message.html,
    },
    {
      from: { name: 'Morgan R at DSPDispatch', email: env.REPLIES_FROM },
      replyTo: own.replyTo,
      to: message.to,
      subject: message.subject,
      text: message.text,
      html: message.html,
    },
  ]);
  // It reads a message of up to 80 KiB, the most the platform queues, as the stream brings it,
  // and none longer.
  const sized = (bytes: number) => {
    const text = 'a'.repeat(bytes - Buffer.byteLength(JSON.stringify({ ...message, text: '' })));
    return { ...message, text };
  };
  assert.equal((await send(sized(80 * 1024 + 1))).status, 413);
  assert.equal(sent.length, 3);
  assert.equal((await send(sized(80 * 1024))).status, 200);
  assert.equal(sent.length, 4);
  env.EMAIL.send = async () => {
    throw new Error('private provider details');
  };
  const failure = await send();
  assert.equal(failure.status, 502);
  assert.deepEqual(await failure.json(), { error: 'email_delivery_failed' });
});
