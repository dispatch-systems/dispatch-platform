import test, { type TestContext } from 'node:test';
import assert from 'node:assert/strict';
import { warm } from '../../frontend/runtime/route-prefetch.js';
import { cancelPrefetches } from '../../frontend/runtime/prefetch.js';
import { cacheLimits, dataCache } from '../../frontend/runtime/data-cache.js';

/** What the queue needs of a browser: its page shown and online, and a clock for `t` to move. */
function browser(t: TestContext) {
  t.mock.timers.enable({ apis: ['setTimeout'] });
  const connection = { saveData: false };
  const previous = new Map<string, PropertyDescriptor | undefined>(
    ['document', 'navigator', 'location'].map((key) => [
      key,
      Object.getOwnPropertyDescriptor(globalThis, key),
    ]),
  );
  Object.defineProperties(globalThis, {
    document: { configurable: true, value: { hidden: false } },
    navigator: { configurable: true, value: { onLine: true, connection } },
    location: { configurable: true, value: { hash: '#example' } },
  });
  t.after(() => {
    cancelPrefetches();
    dataCache.clear();
    for (const [key, descriptor] of previous) {
      if (descriptor) Object.defineProperty(globalThis, key, descriptor);
      else Reflect.deleteProperty(globalThis, key);
    }
  });
  return connection;
}

test('route warmups use custom readers in the existing immediate and queued paths', async (t) => {
  browser(t);
  t.mock.method(globalThis, 'fetch', async () =>
    assert.fail('custom warmup used the plain URL reader'),
  );
  for (const immediate of [true, false]) {
    dataCache.clear();
    const key = '/api/dsp/example';
    const calls: string[] = [];
    warm(
      [
        {
          url: key,
          read: async (signal, priority) => {
            assert.equal(signal.aborted, false);
            calls.push(priority);
            return { value: 42 };
          },
        },
      ],
      'route:example',
      immediate,
    );
    if (!immediate) t.mock.timers.tick(cacheLimits.preloadDelayMs);
    // Selection coalesces with the warmup under the logical key in both paths.
    const value = await dataCache.read(key, async () => assert.fail('warmup did not run'));
    assert.deepEqual(value, { value: 42 });
    assert.deepEqual(calls, [immediate ? 'high' : 'low']);
    assert.equal(dataCache.peek(key).data, value);
  }
});

function queuedWarmups(t: TestContext) {
  const connection = browser(t);
  const asked: string[] = [];
  const queue = (url: string) =>
    warm([{ url, read: async () => asked.push(url) }], `route:${url}`, false);
  return { connection, asked, queue };
}

test('turning on Data Saver discards queued warmups before they start', async (t) => {
  const { connection, asked, queue } = queuedWarmups(t);
  queue('/api/dsp/example');
  connection.saveData = true;
  t.mock.timers.tick(cacheLimits.preloadDelayMs);
  await Promise.resolve();
  assert.deepEqual(asked, []);

  connection.saveData = false;
  queue('/api/dsp/another');
  t.mock.timers.tick(cacheLimits.preloadDelayMs);
  await dataCache.read('/api/dsp/another', async () => assert.fail('the new warmup was dropped'));
  assert.deepEqual(asked, ['/api/dsp/another']);
});

test('a queued warmup outlasts another read being refreshed, but not the session it was queued in', async (t) => {
  const { asked, queue } = queuedWarmups(t);
  dataCache.clear();
  queue('/api/dsp/example');
  dataCache.invalidate((key) => key === '/api/dsp/settings');
  t.mock.timers.tick(cacheLimits.preloadDelayMs);
  await dataCache.read('/api/dsp/example', async () => assert.fail('the warmup was dropped'));
  assert.deepEqual(asked, ['/api/dsp/example']);

  queue('/api/dsp/another');
  dataCache.clear();
  t.mock.timers.tick(cacheLimits.preloadDelayMs);
  await Promise.resolve();
  assert.deepEqual(asked, ['/api/dsp/example']);
});
