import test from 'node:test';
import assert from 'node:assert/strict';
import { ApiError, api, credentials, wordedApi } from '../../frontend/runtime/api.js';
import { verified } from '../../frontend/runtime/access-recovery.js';
import { dataCache } from '../../frontend/runtime/data-cache.js';
import { readSettings, saveSettings } from '../../../settings/api/client.js';
import { sectionResolver } from '../../../settings/api/identities.js';
import type { SettingsAnswer } from '../../../settings/api/index.js';

// The server answers every call with the error code given, as it answers a refused write.
const refusing = (t: test.TestContext, code: string) =>
  t.mock.method(
    globalThis,
    'fetch',
    async () =>
      new Response(JSON.stringify({ error: code, message: code.replaceAll('_', ' ') }), {
        status: 409,
        headers: { 'x-request-id': 'request-1' },
      }),
  );

test("an owner's own error codes read as it words them, and every other as before", async (t) => {
  const api = wordedApi({ example_taken: 'Another example already uses this name.' });
  refusing(t, 'example_taken');
  await assert.rejects(api('/api/dsp/example', { name: 'One' }), {
    name: 'Error',
    code: 'example_taken',
    message: 'Another example already uses this name.',
    status: 409,
    requestId: 'request-1',
  });
  t.mock.restoreAll();
  // Core's own wording, for a code the owner doesn't word.
  refusing(t, 'rate_limited');
  const refused = await api('/api/dsp/example', {}).catch((error: unknown) => error);
  assert.ok(refused instanceof ApiError);
  assert.equal(refused.message, 'Too many attempts. Wait a few minutes and try again.');
});

test("an error a proxy answers with a page of its own reads as a refused request, not as the page's code", async (t) => {
  // Cloudflare answers a server's 502 with its own page.
  t.mock.method(
    globalThis,
    'fetch',
    async () =>
      new Response('<!DOCTYPE html><title>502 Bad gateway</title>', {
        status: 502,
        headers: { 'content-type': 'text/html', 'x-request-id': 'request-2' },
      }),
  );
  await assert.rejects(wordedApi({})('/api/dsp/example', {}), {
    code: 'request_failed',
    message: 'The request could not be completed.',
    status: 502,
    requestId: 'request-2',
  });
});

/** The page's window, for the events a refused request raises. */
const pageWindow = (t: test.TestContext) => {
  const page = new EventTarget();
  Object.defineProperty(globalThis, 'window', { configurable: true, value: page });
  t.after(() => {
    credentials('');
    Reflect.deleteProperty(globalThis, 'window');
  });
  return page;
};

test('a session refused after someone else signed in signs nobody out', async (t) => {
  const page = pageWindow(t);
  let signedOut = 0;
  page.addEventListener('dispatch-signed-out', () => signedOut++);
  let refuse!: () => void;
  t.mock.method(
    globalThis,
    'fetch',
    () =>
      new Promise<Response>((resolve) => {
        refuse = () => resolve(Response.json({ error: 'sign_in_required' }, { status: 401 }));
      }),
  );
  credentials('first-csrf');
  const late = api('/api/dsp/example');
  credentials('');
  credentials('second-csrf');
  refuse();
  await assert.rejects(late, { status: 401 });
  assert.equal(signedOut, 0);

  const own = api('/api/dsp/example');
  refuse();
  await assert.rejects(own, { status: 401 });
  assert.equal(signedOut, 1);
});

test("a request waiting on the person to confirm it's them goes again only in its own session and DSP", async (t) => {
  const page = pageWindow(t);
  let prompts = 0;
  let sent = 0;
  let refused: () => void;
  let prompted: () => void;
  t.mock.method(globalThis, 'fetch', async () => {
    if (sent++) return Response.json({ ok: true });
    refused();
    return Response.json({ error: 'reauthentication_required' }, { status: 403 });
  });
  // Someone confirms it's them once the prompt is up.
  page.addEventListener('dispatch-reauthenticate', () => {
    prompts++;
    setImmediate(() => {
      prompted();
      verified(true);
    });
  });
  /** How a refused request ends when `credentials` become these before its refusal, or its prompt's answer. */
  const ends = async (when: 'refused' | 'prompted', csrf: string, view: string) => {
    prompts = sent = 0;
    const move = () => credentials(csrf, view);
    [refused, prompted] = when === 'refused' ? [move, () => {}] : [() => {}, move];
    credentials('first-csrf', 'north.signed');
    const answer = await api('/api/dsp/example', {}).catch((error: ApiError) => error.code);
    return { answer, prompts, sent };
  };
  // Its DSP opened again, as for a changed role, is the same DSP.
  for (const when of ['refused', 'prompted'] as const)
    assert.deepEqual(await ends(when, 'first-csrf', 'north.signed-again'), {
      answer: { ok: true },
      prompts: 1,
      sent: 2,
    });
  for (const [csrf, view] of [
    ['first-csrf', 'south.signed'],
    ['second-csrf', 'north.signed'],
  ] as const) {
    const dropped = { answer: 'reauthentication_required', sent: 1 };
    assert.deepEqual(await ends('prompted', csrf, view), { ...dropped, prompts: 1 });
    // Whoever is there by then is asked for nothing.
    assert.deepEqual(await ends('refused', csrf, view), { ...dropped, prompts: 0 });
  }
});

test('Settings aliases normalize before raw prefetch and repeated save cache replacement', async (t) => {
  t.after(() => credentials(''));
  credentials('fixture-csrf', 'fixture-view', { id: 'fixture-dsp', customId: 'n1' });
  const section = {
    id: 'dispatch_phone.display',
    page: 'display',
    label: 'Display',
    order: 0,
    scope: 'member',
    custom: true,
    collection: null,
    reader: null,
    fields: [],
    values: { sound: false, notifications: false },
    revision: 7,
    sources: [],
    keywords: [],
  };
  let held = structuredClone(section);
  t.mock.method(
    globalThis,
    'fetch',
    async (_url: string | URL | Request, options?: RequestInit) => {
      if (options?.method === 'POST') {
        const save = JSON.parse(options.body as string) as {
          revision: number;
          values: typeof held.values;
        };
        assert.equal(save.revision, held.revision);
        held = { ...held, values: save.values, revision: held.revision + 1 };
        return Response.json({ section: held, reopen: false });
      }
      return Response.json({ pages: [{ id: 'display' }], sections: [held] });
    },
  );
  // This is the raw API/cache path used by prefetch, without a Settings hook or page.
  await dataCache.read('/api/dsp/settings', (signal) =>
    api<SettingsAnswer>('/api/dsp/settings', undefined, signal),
  );
  let current = readSettings()!.sections[0]!;
  assert.equal(current.id, 'communications.display');
  assert.deepEqual(current.values, { sound: false, notifications: false });
  assert.equal(current.revision, 7);
  for (const sound of [true, false]) {
    await saveSettings('dispatch_phone.display', {
      values: { sound, notifications: false },
      revision: current.revision,
    });
    current = readSettings()!.sections[0]!;
    assert.equal(current.id, 'communications.display');
    assert.equal(current.revision, held.revision);
  }
  assert.equal(current.revision, 9);
  assert.equal(readSettings()!.sections.length, 1);
});

test('section identity families preserve orientation and tenant eligibility', () => {
  const bridge = sectionResolver([
    { id: 'old.display', aliases: ['new.display'], owner: null },
    { id: 'n1_old.display', aliases: ['n1_new.display'], owner: 'n1' },
  ]);
  const future = sectionResolver([
    { id: 'new.display', aliases: ['old.display'], owner: null },
    { id: 'n1_new.display', aliases: ['n1_old.display'], owner: 'n1' },
  ]);
  for (const owner of ['n1', 's2', null, undefined]) {
    for (const id of ['old.display', 'new.display']) {
      assert.equal(bridge(future(id, owner), owner), 'old.display');
      assert.equal(future(bridge(id, owner), owner), 'new.display');
    }
    assert.equal(
      bridge('n1_new.display', owner),
      owner === 'n1' ? 'n1_old.display' : 'n1_new.display',
    );
    assert.equal(
      future('n1_old.display', owner),
      owner === 'n1' ? 'n1_new.display' : 'n1_old.display',
    );
  }
  assert.equal(bridge('unrecognized.display', 'n1'), 'unrecognized.display');
});
