import { useSyncExternalStore } from 'react';

const NARROW = '(max-width: 760px)';
const watch = (changed: () => void) => {
  const query = matchMedia(NARROW);
  query.addEventListener('change', changed);
  return () => query.removeEventListener('change', changed);
};

/** Whether the window is a phone's width, kept current as it changes. */
export const useNarrow = () => useSyncExternalStore(watch, () => matchMedia(NARROW).matches);
