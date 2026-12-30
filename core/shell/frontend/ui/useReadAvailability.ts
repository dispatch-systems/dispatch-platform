import { connectivity, offline } from '../runtime/connectivity.js';
import { useSyncExternalStore } from 'react';

const listeners = new Set<() => void>();
const notify = () => {
  for (const listener of listeners) listener();
};
function subscribe(listener: () => void) {
  if (!listeners.size) {
    connectivity.addEventListener('change', notify);
    document.addEventListener('visibilitychange', notify);
  }
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
    if (!listeners.size) {
      connectivity.removeEventListener('change', notify);
      document.removeEventListener('visibilitychange', notify);
    }
  };
}
const snapshot = () => (offline() ? 'offline' : document.hidden ? 'hidden' : 'ready');

export const useReadAvailability = () => useSyncExternalStore(subscribe, snapshot);
