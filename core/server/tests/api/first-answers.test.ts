import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import http from 'node:http';
import os from 'node:os';
import path from 'node:path';
import { demo, fixture, until } from '../../../shell/tests/support/support.js';

/** What a browser says as it opens the page, beside the session's cookie. */
const OPENING = { 'sec-fetch-dest': 'document' };
/** The answers a page came with, by address; none when it came without. */
const held = (page: string): Record<string, any> | undefined => {
  const data = page.match(
    /<script type="application\/json" id="first-answers">(.*?)<\/script>/,
  )?.[1];
  // Without them, the browser asks for the first two itself while the page's code comes.
  assert.equal(page.includes('href="/api/session"'), data === undefined);
  return data === undefined ? undefined : JSON.parse(data);
};

test("the dashboard's page answers what someone signed in asks first, as each route does, and nobody else", async (t) => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'dispatch-page-'));
  t.after(() => fs.rmSync(root, { recursive: true }));
  fs.mkdirSync(path.join(root, 'dashboard'));
  fs.writeFileSync(
    path.join(root, 'dashboard/index.html'),
    '<!doctype html><html><head><title>Dispatch</title></head><body></body></html>',
  );
  const f = await fixture({ env: { DISPATCH_ARTIFACT_ROOT: root } });
  t.after(f.close);
  const member = await f.client(demo.member);
  const at = f.at(demo.memberDsp);
  const { cookie } = member.headers as { cookie: string };
  const page = (headers: Record<string, string>) =>
    new Promise<{ headers: http.IncomingHttpHeaders; body: string }>((resolve, reject) => {
      http
        .get(f.env.DISPATCH_ORIGIN!, { headers }, (res) => {
          let body = '';
          res.on('data', (chunk) => (body += chunk));
          res.on('end', () => resolve({ headers: res.headers, body }));
        })
        .on('error', reject);
    });

  /** The page as it comes with its answers, once the server has them soon enough. */
  const answered = async (headers: Record<string, string>) => {
    let opened!: Awaited<ReturnType<typeof page>>;
    await until(async () => {
      opened = await page(headers);
      return held(opened.body) !== undefined;
    });
    return opened;
  };

  /** How often the member is said to have opened their DSP. */
  const visits = () =>
    f.database('data/platform/accounts.sqlite', (db) =>
      db
        .prepare("SELECT count(*) opened FROM audit WHERE dsp_id=? AND action='dsp.view_opened'")
        .get(dsp.id),
    );
  const [dsp] = member.session.dsps;

  const opened = await answered({ ...at, ...OPENING, cookie });
  assert.equal(opened.headers['cache-control'], 'no-store');
  assert.equal(opened.headers['content-type'], 'text/html; charset=utf-8');
  const plain = await page(at);
  assert.equal(opened.headers['content-security-policy'], plain.headers['content-security-policy']);
  const answers = held(opened.body)!;
  assert.deepEqual(answers['/api/site'], (await member.get('/api/site')).value);
  assert.deepEqual(answers['/api/session'], (await member.get('/api/session')).value);
  assert.equal(answers['/api/session/dsp'].dsp.id, dsp.id);
  // The view it opened is one of the member's own, and its settings are that view's.
  const view = { ...member.headers, 'x-dispatch-view': answers['/api/session/dsp'].token };
  const settings = await f.request('/api/dsp/settings', undefined, view);
  assert.equal(settings.status, 200);
  assert.deepEqual(answers['/api/dsp/settings'], settings.value);
  // Nobody has opened the DSP until the dashboard says so.
  assert.deepEqual({ ...visits() }, { opened: 0 });
  assert.equal((await member.post('/api/session/dsp', { dspId: dsp.id })).status, 200);
  assert.deepEqual({ ...visits() }, { opened: 1 });

  // The log has each as a request of the member's, naming the page's.
  const asked = f
    .logs()
    .split('\n')
    .filter((line) => line.includes('"http.request"'))
    .map((line) => JSON.parse(line).fields)
    .filter(({ page }) => page === opened.headers['x-request-id']);
  assert.deepEqual(asked.map(({ route }) => route).toSorted(), Object.keys(answers).toSorted());
  for (const { route, status, method, actorId, dspId } of asked) {
    assert.deepEqual([method, status], ['GET', 200], route);
    assert.equal(actorId, route === '/api/site' ? null : member.session.user.id, route);
    assert.equal(dspId, route === '/api/dsp/settings' ? dsp.id : null, route);
  }

  // Nobody signed in, a session that isn't one, what a page asks for beside itself, and a page
  // asked for ahead of someone going there.
  for (const headers of [
    { ...at, ...OPENING },
    { ...at, ...OPENING, cookie: cookie.replace(/=.*/, '=none') },
    { ...at, cookie },
    { ...at, ...OPENING, cookie, 'sec-purpose': 'prefetch;prerender' },
  ])
    assert.equal(held((await page(headers)).body), undefined, JSON.stringify(headers));

  // The admin's page names no DSP, so nothing of one is opened with it.
  const owner = await f.client();
  const admin = await answered({ ...OPENING, cookie: owner.headers.cookie! });
  assert.deepEqual(Object.keys(held(admin.body)!).toSorted(), ['/api/session', '/api/site']);
});
