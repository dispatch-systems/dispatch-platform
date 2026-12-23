import test from 'node:test';
import assert from 'node:assert/strict';
import { demo, fixture } from '../../../shell/tests/support/support.js';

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
  const f = await fixture();
  t.after(f.close);
  const member = await f.client(demo.member);
  const at = f.at(demo.memberDsp);
  const { cookie } = member.headers as { cookie: string };
  const page = (headers: Record<string, string>) => f.request('/', undefined, headers);

  const opened = await page({ ...at, ...OPENING, cookie });
  assert.equal(opened.status, 200);
  assert.equal(opened.headers.get('cache-control'), 'no-store');
  assert.equal(opened.headers.get('content-type'), 'text/html; charset=utf-8');
  const plain = await page(at);
  assert.equal(
    opened.headers.get('content-security-policy'),
    plain.headers.get('content-security-policy'),
  );
  const answers = held(opened.body)!;
  const [dsp] = member.session.dsps;
  assert.deepEqual(answers['/api/site'], (await member.get('/api/site')).value);
  assert.deepEqual(answers['/api/session'], (await member.get('/api/session')).value);
  assert.equal(answers['/api/session/dsp'].dsp.id, dsp.id);
  // The view it opened is one of the member's own, and its settings are that view's.
  const view = { ...member.headers, 'x-dispatch-view': answers['/api/session/dsp'].token };
  const settings = await f.request('/api/dsp/settings', undefined, view);
  assert.equal(settings.status, 200);
  assert.deepEqual(answers['/api/dsp/settings'], settings.value);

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
  const admin = await f.raw('/', undefined, { ...OPENING, cookie: owner.headers.cookie! });
  assert.deepEqual(Object.keys(held(await admin.text())!).toSorted(), [
    '/api/session',
    '/api/site',
  ]);
});
