import { useEffect } from 'react';
import { localDate } from '../../../../../core/shell/frontend/lib/day.js';

const pacificDay = () => localDate('America/Los_Angeles');

// Pacific midnight is always on a UTC hour. Check locally on the hour so both changes
// of daylight saving work, and let the callers refresh on visibility changes.
export function useRollover(refresh: () => void) {
  useEffect(() => {
    let day = pacificDay();
    const hour = 3_600_000;
    let timer: ReturnType<typeof setTimeout>;
    const check = () => {
      clearTimeout(timer);
      timer = setTimeout(check, hour - (Date.now() % hour));
      const now = pacificDay();
      if (now !== day) {
        day = now;
        refresh();
      }
    };
    check();
    return () => clearTimeout(timer);
  }, [refresh]);
}
