// What a member has written and not saved, kept in the browser's tab so a reload, or a sign-in
// that ended by itself, brings it back: until its editor drops it, as it's saved or discarded,
// the member signs out, or a day after it was last written. Each is its member's at one DSP, so
// whoever signs in next in the tab is never shown another's.

const PREFIX = 'dispatch-unfinished:';
const DAY_MS = 24 * 60 * 60 * 1000;
const ofMember = (user: string) => `${PREFIX}${user}:`;

/** Where the tab keeps `what`, as its editor names it, written by `user` at `dsp`. */
export const unfinishedKey = (user: string, dsp: string, what: string) =>
  `${ofMember(user)}${dsp}:${what}`;

/** What's kept at `key`; one a day old or unreadable is dropped. */
export function readUnfinished(key: string): string | undefined {
  try {
    const kept = sessionStorage.getItem(key);
    if (kept === null) return undefined;
    const { at, text } = JSON.parse(kept) as { at: number; text: string };
    if (typeof text === 'string' && Date.now() - at < DAY_MS) return text;
  } catch {
    // Unreadable, it's dropped below.
  }
  dropUnfinished(key);
  return undefined;
}
/** Keeps `text` at `key`. Kept there already, its day still runs from when it was written. */
export function keepUnfinished(key: string, text: string) {
  if (readUnfinished(key) === text) return;
  try {
    sessionStorage.setItem(key, JSON.stringify({ at: Date.now(), text }));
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
/** Drops all `user` has kept in the tab, as they sign out. */
export const dropUnfinishedOf = (user: string) => keys(ofMember(user)).forEach(dropUnfinished);
/** Drops whatever has been kept a day, whoever wrote it. */
export const dropOldUnfinished = () => keys(PREFIX).forEach(readUnfinished);
