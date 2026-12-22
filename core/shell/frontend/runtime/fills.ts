import { useEffect, useSyncExternalStore } from 'react';

// What the parts of the open page ask of the app while they're drawn, granted while any of them
// asks: to fill the window, as one of its tabs may while it is open, the app filling the page as
// it does one that declares `fills`; and to take the place of the app's bar on a narrow screen,
// as what has its own way back to where the bar is.

/** One thing asked of the app, by the parts asking for it now. */
function request() {
  const asking = new Set<object>();
  const listeners = new Set<() => void>();
  return {
    /** Has `part` ask, or no longer. */
    set: (part: object, asks: boolean) => {
      if (asks) asking.add(part);
      else asking.delete(part);
      for (const listener of listeners) listener();
    },
    subscribe: (listener: () => void) => {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
    asked: () => asking.size > 0,
  };
}
const fill = request();
const cover = request();

/** Fills the open page to the window while this is drawn and the window matches `media`. */
export function useFillsWindow(media = 'all') {
  useEffect(() => {
    const query = matchMedia(media);
    const part = {};
    const update = () => fill.set(part, query.matches);
    update();
    query.addEventListener('change', update);
    return () => {
      query.removeEventListener('change', update);
      fill.set(part, false);
    };
  }, [media]);
}

/** Whether a part of the open page asks it to fill the window. */
export const useFillRequested = () => useSyncExternalStore(fill.subscribe, fill.asked);

/** Takes the place of the app's bar on a narrow screen while this is drawn and `covering`: for
 * what has its own way back to where the bar is. */
export function useCoversBar(covering: boolean) {
  useEffect(() => {
    if (!covering) return;
    const part = {};
    cover.set(part, true);
    return () => cover.set(part, false);
  }, [covering]);
}

/** Whether a part of the open page takes the place of the app's bar. */
export const useBarCovered = () => useSyncExternalStore(cover.subscribe, cover.asked);
