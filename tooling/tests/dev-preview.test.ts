import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { createHash, createHmac } from 'node:crypto';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import test from 'node:test';
import { startPreview } from '../dev/dev-server.js';
import { demo, until } from '../../core/shell/tests/support/support.js';

test('parallel worktree previews isolate ports, files, fixtures and browser sessions, and sign in without a limit', async (t) => {
  const root = fs.mkdtempSync(path.join(fs.realpathSync(os.tmpdir()), 'dispatch-preview-test-'));
  const worktrees = ['first', 'second'].map((name) => {
    const cwd = path.join(root, name);
    fs.mkdirSync(path.join(cwd, 'app/frontend'), { recursive: true });
    fs.writeFileSync(
      path.join(cwd, 'vite.config.ts'),
      `export default { server: { fs: { allow: [${JSON.stringify(cwd)}] } } };`,
    );
    for (const owner of ['n1', 's2']) {
      const dir = path.join(cwd, `features/custom/${owner}/probe/frontend`);
      fs.mkdirSync(dir, { recursive: true });
      fs.writeFileSync(
        path.join(dir, 'feature.ts'),
        `export const label = '${owner} private feature';`,
      );
    }
    fs.writeFileSync(path.join(cwd, 'app/frontend/index.html'), `<h1>${name} worktree</h1>`);
    fs.writeFileSync(
      path.join(cwd, 'app/frontend/entry.js'),
      'export const value = 1; if (import.meta.hot) import.meta.hot.accept();',
    );
    return cwd;
  });
  const started = await Promise.allSettled(
    worktrees.map((cwd) => startPreview({ cwd, host: '127.0.0.1', port: 0 })),
  );
  const previews = started.flatMap((result) =>
    result.status === 'fulfilled' ? [result.value] : [],
  );
  t.after(async () => {
    try {
      await Promise.all(previews.map((preview) => preview.close()));
    } finally {
      fs.rmSync(root, { recursive: true, force: true });
    }
  });
  for (const result of started) if (result.status === 'rejected') throw result.reason;
  const [first, second] = previews as [(typeof previews)[number], (typeof previews)[number]];
  assert.notEqual(first.origin, second.origin);
  assert.notEqual(first.root, second.root);
  for (const [index, preview] of previews.entries()) {
    const html = await (await fetch(preview.origin)).text();
    assert(html.includes(`${index === 0 ? 'first' : 'second'} worktree`));
    assert(html.includes('/@vite/client'));
  }

  const sockets = await Promise.all(
    previews.map(async ({ origin }) => {
      const client = await (await fetch(origin + '/@vite/client')).text();
      const token = client.match(/const wsToken = "([^"]+)"/)?.[1];
      assert(token, 'Vite must supply its HMR token');
      const socket = new WebSocket(origin.replace('http:', 'ws:') + '/?token=' + token, 'vite-hmr');
      const messages: { type: string; updates?: { path: string }[] }[] = [];
      socket.addEventListener('message', (event) => messages.push(JSON.parse(String(event.data))));
      await until(async () => messages.some((message) => message.type === 'connected'));
      assert.equal((await fetch(origin + '/entry.js')).status, 200);
      return { socket, messages };
    }),
  );
  fs.writeFileSync(
    path.join(worktrees[0]!, 'app/frontend/entry.js'),
    'export const value = 2; if (import.meta.hot) import.meta.hot.accept();',
  );
  await until(async () =>
    sockets[0]!.messages.some((message) =>
      message.updates?.some((update) => update.path === '/entry.js'),
    ),
  );
  assert(!sockets[1]!.messages.some((message) => message.type === 'update'));
  for (const { socket } of sockets) socket.close();

  // Entry links establish independent demo sessions in browsers with no cookies.
  const enter = async (preview: typeof first) => {
    const response = await fetch(preview.previewUrl, { redirect: 'manual' });
    assert.equal(response.status, 303);
    assert.equal(response.headers.get('location'), '/');
    assert.equal(response.headers.get('cache-control'), 'no-store');
    assert.equal(response.headers.get('referrer-policy'), 'no-referrer');
    const cookie = response.headers.getSetCookie()[0]!;
    assert(cookie.startsWith(`dispatch_preview_${new URL(preview.origin).port}=`));
    assert(cookie.includes('HttpOnly'));
    assert(cookie.includes('SameSite=Strict'));
    return cookie.split(';')[0]!;
  };
  const session = async (preview: typeof first, cookie: string) => {
    const response = await fetch(preview.origin + '/api/session', { headers: { cookie } });
    return { status: response.status, value: await response.json() };
  };
  const invalid = await fetch(first.origin + new URL(second.previewUrl).pathname);
  assert.equal(invalid.status, 404);
  assert.equal(invalid.headers.get('set-cookie'), null);
  const wrongMethod = await fetch(first.previewUrl, { method: 'POST' });
  assert.equal(wrongMethod.status, 405);
  assert.equal(wrongMethod.headers.get('set-cookie'), null);
  // Each entry signs the owner in, which a preview never limits: not even with their attempts
  // used up.
  const accounts = new DatabaseSync(path.join(first.root, 'data/platform/accounts.sqlite'));
  accounts.exec('PRAGMA busy_timeout=5000');
  accounts
    .prepare("INSERT INTO throttle(key,count,reset_at,namespace) VALUES (?,10,?,'login')")
    .run(
      createHash('sha256').update(`login:email:${demo.email}`).digest('hex'),
      Date.now() + 900_000,
    );
  accounts.close();
  const [firstBrowser, secondBrowser] = await Promise.all([enter(first), enter(first)]);
  assert.notEqual(firstBrowser, secondBrowser);
  const firstSession = await session(first, firstBrowser);
  const secondSession = await session(first, secondBrowser);
  for (const result of [firstSession, secondSession]) {
    assert.equal(result.status, 200);
    assert.equal(result.value.user.email, demo.email);
    assert.equal(result.value.user.platformOwner, true);
  }
  assert.equal((await session(second, firstBrowser)).status, 401);
  assert.equal((await session(second, await enter(second))).status, 200);

  // The backend's paths outside /api reach it too, as Slack and MCP clients call them at the
  // preview's own address, rather than the frontend answering them.
  const discovery = await fetch(first.origin + '/.well-known/oauth-authorization-server');
  assert.equal(discovery.status, 200);
  assert.equal(typeof (await discovery.json()).token_endpoint, 'string');
  const fromSlack = await fetch(first.origin + '/slack/events', { method: 'POST', body: '{}' });
  assert.equal(fromSlack.status, 401);
  assert.equal((await fromSlack.json()).error, 'slack_unsigned');
  const logout = await fetch(first.origin + '/api/auth/logout', {
    method: 'POST',
    headers: {
      origin: first.origin,
      cookie: firstBrowser,
      'content-type': 'application/json',
      'x-csrf-token': firstSession.value.csrf,
    },
    body: '{}',
  });
  assert.equal(logout.status, 200);
  assert.equal((await session(first, firstBrowser)).status, 401);
  assert.equal((await session(first, secondBrowser)).status, 200);
  assert.equal((await session(first, await enter(first))).status, 200);

  // A real browser sends all same-host cookies, regardless of their ports.
  const jar = new Map<string, string>();
  async function request(origin: string, url: string, body?: unknown, csrf?: string) {
    const response = await fetch(origin + url, {
      method: body === undefined ? 'GET' : 'POST',
      headers: {
        origin,
        'content-type': 'application/json',
        cookie: [...jar].map(([key, value]) => `${key}=${value}`).join('; '),
        ...(csrf ? { 'x-csrf-token': csrf } : {}),
      },
      body: body === undefined ? undefined : JSON.stringify(body),
    });
    for (const cookie of response.headers.getSetCookie()) {
      const pair = cookie.split(';')[0]!;
      const equal = pair.indexOf('=');
      jar.set(pair.slice(0, equal), pair.slice(equal + 1));
      assert(cookie.includes('HttpOnly'));
      assert(cookie.includes('SameSite=Strict'));
      assert(!pair.startsWith('dispatch_session='));
      assert(!pair.startsWith('dispatch_observation_read='));
    }
    return { status: response.status, value: await response.json() };
  }
  const signedIn = await request(first.origin, '/api/auth/login', {
    email: demo.email,
    password: demo.password,
  });
  assert.equal(signedIn.status, 200);
  const owner = await request(first.origin, '/api/session');
  assert.equal(owner.value.user.platformOwner, true);
  // Even copying a canonical session cookie cannot authenticate the other preview.
  jar.set('dispatch_session', [...jar.values()][0]!);
  assert.equal((await request(second.origin, '/api/session')).status, 401);
  // The member signs in at their DSP's own address on the other preview.
  const memberOrigin = `http://${demo.memberDsp}.localhost:${new URL(second.origin).port}`;
  assert.equal(
    (
      await request(memberOrigin, '/api/auth/login', {
        email: demo.member,
        password: demo.password,
      })
    ).status,
    200,
  );
  // Beside the sessions, the browser's mark of the accounts it signed in to.
  assert.equal([...jar.keys()].filter((name) => !name.endsWith('dispatch_browser')).length, 3);
  const member = await request(memberOrigin, '/api/session');
  assert.equal(member.value.user.platformOwner, false);
  const cookie = [...jar].map(([name, value]) => `${name}=${value}`).join('; ');
  for (const [code, status] of [
    ['n1', 200],
    ['s2', 404],
  ] as const) {
    const source = `/@fs${fs.realpathSync(worktrees[1]!)}/features/custom/${code}/probe/frontend/feature.ts`;
    const answer = await fetch(memberOrigin + source, { headers: { cookie } });
    assert.equal(answer.status, status);
    if (status === 200) assert.match(await answer.text(), /n1 private feature/);
  }
  assert.equal((await request(first.origin, '/api/session')).value.user.platformOwner, true);
  assert.notEqual(owner.value.user.id, member.value.user.id);
  assert.equal((await request(first.origin, '/api/auth/logout', {})).status, 403);
  assert.equal((await request(first.origin, '/api/auth/logout', {}, owner.value.csrf)).status, 200);
  assert.equal((await request(first.origin, '/api/session')).status, 401);
  assert.equal((await request(memberOrigin, '/api/session')).status, 200);

  // Observation access also ignores ports in a browser's jar. Exercise its real host
  // exchange through the proxy, where direct backend auth tests cannot catch a lost cookie.
  assert.equal(
    (
      await request(first.origin, '/api/auth/login', {
        email: demo.email,
        password: demo.password,
      })
    ).status,
    200,
  );
  const credentialPath = path.join(first.root, 'observation.json');
  execFileSync(
    path.resolve(process.env.DISPATCH_TEST_BINARY ?? 'target/debug/dispatch-backend'),
    ['observation-session', credentialPath],
    {
      env: {
        ...process.env,
        NODE_ENV: 'development',
        DISPATCH_ENVIRONMENT: 'preview',
        DISPATCH_STATE_ROOT: first.root,
        DISPATCH_PROVIDER_MODE: 'fixture',
        DISPATCH_ORIGIN: first.origin,
      },
      stdio: 'pipe',
    },
  );
  const credential = JSON.parse(fs.readFileSync(credentialPath, 'utf8'));
  fs.unlinkSync(credentialPath);
  const observation = await request(first.origin, '/api/auth/observation', {
    token: credential.token,
  });
  assert.equal(observation.status, 200);
  const observationCookie = `dispatch_preview_observation_${new URL(first.origin).port}`;
  assert(jar.has(observationCookie));
  const observed = await request(first.origin, '/api/session');
  assert.equal(observed.status, 200);
  assert.equal(observed.value.readOnly, true);
  assert.equal(observed.value.user.email, demo.email);
  const denied = await request(first.origin, '/api/auth/forgot-password', { email: demo.email });
  assert.equal(denied.status, 403);
  assert.equal(denied.value.error, 'observation_read_only');
  assert.equal((await request(memberOrigin, '/api/session')).value.readOnly, false);
  assert.equal((await request(second.origin, '/api/session')).status, 401);

  const normalCookies = [...jar].map(([key, value]) => `${key}=${value}`).join('; ');
  for (const invalid of [
    `${observationCookie}=${credential.token}`,
    `${observationCookie}=`,
    observationCookie,
  ]) {
    const response = await fetch(first.origin + '/api/session', {
      headers: { cookie: `${normalCookies}; ${invalid}` },
    });
    assert.equal(response.status, 401);
    assert.equal((await response.json()).error, 'sign_in_required');
  }
  // A genuinely expired grant, rather than a forged signature, must not be dropped by
  // the proxy and thereby expose the valid ordinary owner session in the same jar.
  const claims = JSON.parse(
    Buffer.from(credential.token.split(':')[1], 'base64url').toString('utf8'),
  );
  claims.expiresAt = Date.now() - 1_000;
  claims.issuedAt = claims.expiresAt - 900_000;
  const unsigned = `observation-read:${Buffer.from(JSON.stringify(claims)).toString('base64url')}`;
  const signature = createHmac(
    'sha256',
    fs.readFileSync(path.join(first.root, 'data/platform/platform.key')),
  )
    .update(unsigned)
    .digest('base64url');
  jar.set(observationCookie, `${unsigned}:${signature}`);
  assert.equal((await request(first.origin, '/api/session')).status, 401);
  assert.equal((await request(memberOrigin, '/api/session')).status, 200);
  jar.delete(observationCookie);
  const restored = await request(first.origin, '/api/session');
  assert.equal(restored.status, 200);
  assert.equal(restored.value.readOnly, false);

  // An explicit occupied port fails, without taking over or stopping its owner.
  await assert.rejects(
    startPreview({ host: '127.0.0.1', port: Number(new URL(first.origin).port) }),
    { code: 'EADDRINUSE' },
  );
  assert.equal((await fetch(first.origin)).status, 200);
  await first.close();
  assert.equal(fs.existsSync(first.root), false);
  assert.equal((await request(memberOrigin, '/api/session')).status, 200);
  // Started again at its address with its entry, as `dispatchdev preview` restarts it, the link
  // it printed signs in on the new one.
  const again = await startPreview({
    cwd: worktrees[0],
    host: '127.0.0.1',
    port: Number(new URL(first.origin).port),
    entry: first.previewUrl.split('/__preview/')[1],
  });
  previews.push(again);
  assert.equal(again.previewUrl, first.previewUrl);
  assert.equal((await fetch(first.previewUrl, { redirect: 'manual' })).status, 303);
  await again.close();
  await second.close();
  assert.equal(fs.existsSync(second.root), false);
});

test('preview configuration refuses public wildcard bindings and invalid ports', async () => {
  for (const host of ['0.0.0.0', '::', '[::]', '*'])
    await assert.rejects(startPreview({ host }), /must name one address/);
  for (const port of [-1, 65536, 1.5, NaN])
    await assert.rejects(startPreview({ port }), /must be an integer/);
  await assert.rejects(startPreview({ entry: 'guessable' }), /must be a random UUID/);
});
