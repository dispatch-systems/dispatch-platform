import assert from 'node:assert/strict';
import { resolveObjectURL } from 'node:buffer';
import test, { type TestContext } from 'node:test';
import { setImmediate } from 'node:timers/promises';
import { dataCache } from '../../frontend/runtime/data-cache.js';
import { watchPicture, type ShownPicture } from '../../frontend/runtime/pictures.js';

const url = '/api/dsp/people/example/photo?v=1';

/** Deliver intersections and responses on demand, even after disconnect or abort. */
function page(t: TestContext) {
  let notify: (entries: { isIntersecting: boolean }[]) => void;
  Object.defineProperty(globalThis, 'IntersectionObserver', {
    configurable: true,
    value: class {
      constructor(callback: typeof notify) {
        notify = callback;
      }
      observe() {}
      disconnect() {}
    },
  });
  t.after(() => {
    dataCache.clear();
    Reflect.deleteProperty(globalThis, 'IntersectionObserver');
  });
  const requests: {
    signal: AbortSignal;
    answer: (response: Response) => void;
    drop: () => void;
  }[] = [];
  t.mock.method(
    globalThis,
    'fetch',
    (_: string, { signal }: { signal: AbortSignal }) =>
      new Promise<Response>((answer, reject) => {
        requests.push({ signal, answer, drop: () => reject(new TypeError('disconnected')) });
      }),
  );
  const created = t.mock.method(URL, 'createObjectURL');
  function mount(address = url, shared = true) {
    let image: ShownPicture | undefined;
    const leave = watchPicture(
      {} as Element,
      address,
      shared ? dataCache.session : undefined,
      (next) => {
        image = next;
      },
    );
    const intersect = notify;
    return {
      near: (isIntersecting = true) => intersect([{ isIntersecting }]),
      leave,
      get image() {
        return image;
      },
    };
  }
  return { mount, requests, created };
}

test('only nearby avatars join a photo, until the last one leaves or fails to display it', async (t) => {
  const { mount, requests } = page(t);
  const first = mount(),
    second = mount(),
    third = mount(),
    later = mount();
  first.near(false);
  assert.equal(requests.length, 0);
  first.near();
  first.near();
  second.near();
  third.near();
  assert.equal(requests.length, 1);
  first.leave();
  assert.equal(requests[0]!.signal.aborted, false);
  requests[0]!.answer(new Response('photo'));
  await setImmediate();
  assert.equal(first.image, undefined);
  const photo = second.image!;
  assert.equal(third.image!.src, photo.src);
  assert.equal(later.image?.src, undefined);
  later.near();
  assert.equal(requests.length, 1);
  assert.equal(later.image?.src, photo.src);
  photo.lost();
  second.leave();
  assert.equal(second.image, undefined);
  third.leave();
  assert.ok(resolveObjectURL(photo.src));
  later.image!.lost();
  assert.equal(resolveObjectURL(photo.src), undefined);
  const retry = mount();
  retry.near();
  assert.equal(requests.length, 2);
  retry.leave();
  assert.ok(requests[1]!.signal.aborted);
});

test('a view change clears displayed and pending photos, including queued intersections', async (t) => {
  const { mount, requests, created } = page(t);
  const visible = mount(),
    pending = mount(url + '2'),
    waiting = mount();
  visible.near();
  pending.near();
  assert.equal(requests.length, 2);
  requests[0]!.answer(new Response('old'));
  await setImmediate();
  const old = visible.image!;
  dataCache.clear();
  assert.equal(visible.image, undefined);
  assert.equal(resolveObjectURL(old.src), undefined);
  assert.ok(requests[1]!.signal.aborted);
  waiting.near();
  assert.equal(requests.length, 2);

  const current = mount(url + '2');
  current.near();
  requests[2]!.answer(new Response('new'));
  requests[1]!.answer(new Response('late'));
  await setImmediate();
  assert.equal(created.mock.callCount(), 2);
  assert.equal(pending.image, undefined);
  pending.leave();
  old.lost();
  const another = mount(url + '2');
  another.near();
  assert.equal(another.image!.src, current.image!.src);
  const src = current.image!.src;
  current.leave();
  another.leave();
  assert.equal(resolveObjectURL(src), undefined);
});

test('a retry survives a late failure and cleanup of the previous request', async (t) => {
  const { mount, requests } = page(t);
  const gone = mount(),
    dropped = mount(),
    retry = mount();
  gone.near();
  gone.leave();
  gone.near();
  dropped.near();
  requests[1]!.drop();
  await setImmediate();
  retry.near();
  requests[0]!.drop();
  dropped.leave();
  await setImmediate();
  const joined = mount();
  joined.near();
  assert.equal(requests.length, 3);
  requests[2]!.answer(new Response('retried'));
  await setImmediate();
  assert.equal(dropped.image, undefined);
  assert.equal(joined.image!.src, retry.image!.src);
  joined.leave();
  retry.leave();
});

test('ordinary previews still have independent requests and addresses', async (t) => {
  const { mount, requests } = page(t);
  const a = mount(url, false),
    b = mount(url, false);
  a.near();
  b.near();
  assert.equal(requests.length, 2);
  for (const request of requests) request.answer(new Response('preview'));
  await setImmediate();
  assert.notEqual(a.image!.src, b.image!.src);
  const src = b.image!.src;
  a.leave();
  assert.ok(resolveObjectURL(src));
  b.leave();
  assert.equal(resolveObjectURL(src), undefined);
});
