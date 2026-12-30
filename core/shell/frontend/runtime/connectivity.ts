import { backoff } from '../lib/backoff.js';
import { connected, offline, setConnectivity } from '../lib/connectivity.js';

// Readers subscribe here so even a page with only a watcher starts the shared check.
export { connected, connectivity } from '../lib/connectivity.js';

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
  setConnectivity('online');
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
    const answer = (await response.json()) as { status?: unknown };
    ready = response.ok && answer?.status === 'ready';
  } catch {
    // A captive portal can answer with its own page instead.
  }
  if (request.signal.aborted) return;
  pending = undefined;
  if (ready) {
    if (!connected()) resume();
    return;
  }
  if (!offline()) setConnectivity('offline');
  retry = setTimeout(() => void check(), backoff(failures++));
}

function disconnected() {
  reset();
  setConnectivity('checking');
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
    // A deadline can be the first sign of it. Leaving a page cancels its reads on purpose.
    const reason: unknown = init.signal?.reason;
    const timedOut = reason instanceof DOMException && reason.name === 'TimeoutError';
    if (
      started === generation &&
      connected() &&
      !pending &&
      navigator.onLine === false &&
      (!init.signal?.aborted || timedOut)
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
