import { useEffect } from 'react';

// What a member has written and not saved, kept in the browser's tab so a reload, or a sign-in
// that ended by itself, brings it back: until its editor drops it, as it's saved or discarded,
// the member signs out, here or in another tab, or a day after it was last written. Each is kept
// for the account signed in as it's written, so whoever signs in next in the tab is never shown
// another's.

const PREFIX = 'dispatch-unfinished:';
const DAY_MS = 24 * 60 * 60 * 1000;
/** How often an open page drops what is kept no longer. */
const SWEEP_MS = 60_000;

/** The account signed in, or the last that was, and when it came in here. */
let account = '';
let since = 0;
/** Has what's kept from now on kept for the account `user`, as it signs in. */
export function keepUnfinishedFor(user: string) {
  account = user;
  since = Date.now();
}
/** What each key of the account's begins with; the browser keeps there when it last signed out. */
const ofAccount = () => `${PREFIX}${account}:`;
/** When the account that wrote what's at `key` last signed out in this browser. */
const signedOutAt = (key: string) =>
  Number(localStorage.getItem(key.slice(0, key.indexOf(':', PREFIX.length) + 1)));

/** Where the tab keeps `what`, as its editor names it, written by whoever acts as `user` at `dsp`. */
export const unfinishedKey = (user: string, dsp: string, what: string) =>
  `${ofAccount()}${user}:${dsp}:${what}`;

/** What's kept at `key`; one a day old, from before its writer signed out, or unreadable is
 * dropped. */
export function readUnfinished(key: string): string | undefined {
  try {
    const kept = sessionStorage.getItem(key);
    if (kept === null) return undefined;
    const { at, text } = JSON.parse(kept) as { at: number; text: string };
    if (typeof text === 'string' && Date.now() - at < DAY_MS && at > signedOutAt(key)) return text;
  } catch {
    // Unreadable, it's dropped below.
  }
  dropUnfinished(key);
  return undefined;
}
/** Keeps `text` at `key`, unless its writer has signed out since they came in here: an editor
 * still open in another tab keeps nothing more. Kept there already, its day still runs from when it
 * was written. */
export function keepUnfinished(key: string, text: string) {
  if (readUnfinished(key) === text) return;
  // Before it's asked when they signed out, so another tab doing so meanwhile drops it too.
  const at = Date.now();
  try {
    if (since > signedOutAt(key)) sessionStorage.setItem(key, JSON.stringify({ at, text }));
  } catch {
    // Not kept in the tab, it's still in its editor.
  }
}
export function dropUnfinished(key: string) {
  try {
    sessionStorage.removeItem(key);
  } catch {
    // A tab that keeps nothing has nothing to drop.
  }
}

function keys(prefix: string) {
  try {
    return Object.keys(sessionStorage).filter((key) => key.startsWith(prefix));
  } catch {
    return [];
  }
}
/** Drops all that's kept for the account signed in, as it signs out: this tab's now, and the
 * browser's other tabs' as each next looks. */
export function dropAccountUnfinished() {
  keys(ofAccount()).forEach(dropUnfinished);
  try {
    localStorage.setItem(ofAccount(), String(Date.now()));
  } catch {
    // Another tab's then goes a day after it was written.
  }
}
/** Drops what is kept no longer, whoever wrote it, while the page is open, signed in or not. */
export function useUnfinishedSweep() {
  useEffect(() => {
    const sweep = () => keys(PREFIX).forEach(readUnfinished);
    sweep();
    const timer = setInterval(sweep, SWEEP_MS);
    return () => clearInterval(timer);
  }, []);
}
