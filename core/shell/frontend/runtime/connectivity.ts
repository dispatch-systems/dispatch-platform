import { backoff } from '../lib/backoff.js';

// One answer per tab for both page reads and live updates. The browser can keep reporting
// offline even as Dispatch answers. Pause new reads while checking, but only show the
// offline notice if the check fails.
export const connectivity = new EventTarget();
let state: 'online' | 'checking' | 'offline' = 'online';
export const connected = () => state === 'online';
export const offline = () => state === 'offline';

let generation = 0;
let failures = 0;
let pending: AbortController | undefined;
let retry: ReturnType<typeof setTimeout> | undefined;

function reset() {
  generation++;
  pending?.abort();
  pending = undefined;
  clearTimeout(retry);
  failures = 0;
}

function resume() {
  reset();
  state = 'online';
  connectivity.dispatchEvent(new Event('change'));
  connectivity.dispatchEvent(new Event('online'));
}

async function check() {
  if (pending || document.hidden) return;
  clearTimeout(retry);
  const request = new AbortController();
  pending = request;
  let ready = false;
  try {
    const response = await fetch('/api/health', {
      cache: 'no-store',
      signal: AbortSignal.any([request.signal, AbortSignal.timeout(5000)]),
    });
    ready = response.ok && (await response.json()).status === 'ready';
  } catch {
    // A captive portal can answer with its own page instead.
  }
  if (request.signal.aborted) return;
  pending = undefined;
  if (ready) {
    if (!connected()) resume();
    return;
  }
  if (!offline()) {
    state = 'offline';
    connectivity.dispatchEvent(new Event('change'));
  }
  retry = setTimeout(check, backoff(failures++));
}

function disconnected() {
  reset();
  state = 'checking';
  connectivity.dispatchEvent(new Event('change'));
  void check();
}

// A fresh Dispatch reply also settles a check, even if the health route alone is blocked.
// A request started before a network change says nothing about the new network.
export async function dispatchFetch(url: string, init: RequestInit) {
  const started = generation;
  try {
    const response = await fetch(url, init);
    if (
      started === generation &&
      (pending || !connected()) &&
      response.ok &&
      response.headers.has('x-request-id')
    ) {
      if (connected()) reset();
      else resume();
    }
    return response;
  } catch (error) {
    // A second loss while the browser still reports offline won't fire another event.
    if (
      started === generation &&
      connected() &&
      !pending &&
      navigator.onLine === false &&
      !init.signal?.aborted
    ) {
      reset();
      void check();
    }
    throw error;
  }
}

if (typeof window !== 'undefined') {
  window.addEventListener('offline', disconnected);
  window.addEventListener('online', resume);
  document.addEventListener('visibilitychange', () => {
    if (!document.hidden && !connected()) void check();
  });
  if (navigator.onLine === false) disconnected();
}
