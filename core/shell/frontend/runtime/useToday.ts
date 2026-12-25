import { useCallback, useSyncExternalStore } from 'react';
import { localDate } from '../lib/day.js';

/** How often an open page looks for a new day. */
const TICK_MS = 1000;

// Looked for rather than timed to midnight, as a timer stands still while a computer sleeps.
// A hidden tab's timers run late, so it also looks as it comes back.
function subscribe(look: () => void) {
  const timer = setInterval(look, TICK_MS);
  document.addEventListener('visibilitychange', look);
  return () => {
    clearInterval(timer);
    document.removeEventListener('visibilitychange', look);
  };
}

/** Today in `timezone`, `YYYY-MM-DD`, moving on at its midnight while the page is open. */
export const useToday = (timezone: string) =>
  useSyncExternalStore(
    subscribe,
    useCallback(() => localDate(timezone), [timezone]),
  );
