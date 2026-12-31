import { dispatchFetch } from './connectivity.js';
import { performancePolicy } from '../lib/performance-policy.js';
import { useEffect } from 'react';
import { onActivity } from './activity.js';
import { saveNavigationState, takeRestoredScrollPosition } from './navigation-state.js';

let writes = 0;
export function beginBrowserWrite() {
  writes++;
  return () => {
    writes--;
  };
}

let unsaved = 0;
/**
 * Keeps the page while it holds unsaved work, until what this answers is called: no update
 * reloads it, and the browser asks before its tab closes or reloads.
 */
export function keepUnsaved() {
  const ask = (event: BeforeUnloadEvent) => event.preventDefault();
  unsaved++;
  window.addEventListener('beforeunload', ask);
  return () => {
    unsaved--;
    window.removeEventListener('beforeunload', ask);
  };
}
/** Keeps the page, as `keepUnsaved` does, while an editor has unsaved changes. */
export function useKeepUnsaved(dirty: boolean) {
  useEffect(() => (dirty ? keepUnsaved() : undefined), [dirty]);
}

/** Whether a reload would lose work: a write still on its way, or unsaved changes. */
const unfinished = () => writes > 0 || unsaved > 0;

/** The build the page came from; none in Vite development sessions, which use HMR. */
const pageBuild = () =>
  document.querySelector<HTMLMetaElement>('meta[name="dispatch-build"]')?.content;

/** The build the server has ready, when it isn't `build`. */
async function newerBuild(build: string, signal: AbortSignal) {
  try {
    const response = await dispatchFetch('/api/browser-update', {
      cache: 'no-store',
      signal: AbortSignal.any([signal, AbortSignal.timeout(5000)]),
    });
    if (!response.ok) return undefined;
    const next = (await response.json()) as { ready?: unknown; build?: unknown };
    return next.ready === true &&
      typeof next.build === 'string' &&
      /^[a-f0-9]{64}$/.test(next.build) &&
      next.build !== build
      ? next.build
      : undefined;
  } catch {
    return undefined; // An unreachable or restarting server is never a reload signal.
  }
}

let reloading = false;
/** Reloads the page into `build`, unless it did just now; whether the page is reloading. */
function reloadInto(build: string) {
  if (reloading) return true;
  try {
    const guardKey = 'dispatch:browser-update:last';
    const last = JSON.parse(sessionStorage.getItem(guardKey) || 'null') as {
      build?: string;
      at?: number;
    } | null;
    if (last?.build === build && Date.now() - (last.at ?? 0) < 300_000) return false;
    sessionStorage.setItem(guardKey, JSON.stringify({ build, at: Date.now() }));
    saveNavigationState();
  } catch {
    // Without storage we cannot protect navigation state or prevent reload loops.
    return false;
  }
  reloading = true;
  location.reload();
  return true;
}

/**
 * Reloads a page that could not load if a newer build is out, since the server keeps only that
 * build's scripts; whether the page is reloading. `signal` ends it once the page is left.
 */
export async function reloadIfNewer(signal: AbortSignal) {
  const build = pageBuild();
  const newer = build ? await newerBuild(build, signal) : undefined;
  if (!newer || signal.aborted || unfinished()) return false;
  return reloadInto(newer);
}

export function useBrowserUpdate(enabled: boolean) {
  useEffect(() => {
    if (!enabled) return;
    const build = pageBuild();
    if (!build) return;
    let lastActivity = performance.now();
    let candidate: string | undefined;
    let checkedAt = 0;
    let checking = false;
    const controller = new AbortController();
    const activity = () => {
      lastActivity = performance.now();
    };
    const unwatch = onActivity(activity);
    const blocked = () =>
      document.hidden ||
      unfinished() ||
      Boolean(
        document.querySelector(
          'form, [role="dialog"], [aria-busy="true"], [contenteditable="true"]',
        ),
      );
    const check = async () => {
      if (checking || document.hidden) return;
      checking = true;
      candidate = await newerBuild(build, controller.signal);
      checkedAt = performance.now();
      checking = false;
    };
    const tick = () => {
      if (!candidate || blocked() || performance.now() - lastActivity < 2000) return;
      if (performance.now() - checkedAt > 1500) {
        void check();
        return;
      }
      reloadInto(candidate);
    };
    const visible = () => {
      activity();
      if (!document.hidden) void check();
    };
    document.addEventListener('visibilitychange', visible);
    const polling = window.setInterval(() => void check(), performancePolicy.browserUpdatePollMs);
    const idle = window.setInterval(tick, 500);
    void check();
    return () => {
      controller.abort();
      clearInterval(polling);
      clearInterval(idle);
      unwatch();
      document.removeEventListener('visibilitychange', visible);
    };
  }, [enabled]);
  useEffect(() => {
    if (!enabled) return;
    const saved = takeRestoredScrollPosition();
    if (!saved) return;
    const deadline = performance.now() + 10_000;
    const restore = () => {
      if (location.hash !== saved.hash || performance.now() > deadline) {
        clearInterval(timer);
        return;
      }
      if (document.documentElement.scrollHeight >= saved.y + innerHeight) {
        window.scrollTo(saved.x, saved.y);
        clearInterval(timer);
      }
    };
    const timer = window.setInterval(restore, 100);
    const cancel = () => clearInterval(timer);
    const cancelEvents = ['pointerdown', 'keydown', 'wheel', 'touchstart'];
    for (const event of cancelEvents)
      window.addEventListener(event, cancel, { once: true, passive: true });
    return () => {
      clearInterval(timer);
      for (const event of cancelEvents) window.removeEventListener(event, cancel);
    };
  }, [enabled]);
}
