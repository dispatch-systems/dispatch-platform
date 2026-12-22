import { useEffect } from 'react';
import { localDate } from '../../../../core/shell/frontend/lib/day.js';

/** The games' day, YYYY-MM-DD. */
export const pacificDay = () => localDate('America/Los_Angeles');
const hour = 3_600_000;

// Pacific midnight is always on a UTC hour, including both daylight saving changes.
// If the browser reaches midnight first, keep checking until the server agrees.
// Each successful board read refreshes any open leaderboard through the host.
export function useRollover(refresh: () => void, serverDay?: string) {
  useEffect(() => {
    let day = pacificDay();
    let retry = 15_000;
    let timer: ReturnType<typeof setTimeout>;
    const behind = () => serverDay !== undefined && serverDay < day;
    const schedule = () => {
      let delay = hour - (Date.now() % hour);
      if (behind()) {
        delay = Math.min(delay, retry);
        retry = Math.min(hour, retry * 2);
      }
      timer = setTimeout(check, delay);
    };
    const check = () => {
      const previous = day;
      day = pacificDay();
      if (previous !== day || behind()) refresh();
      schedule();
    };
    schedule();
    return () => clearTimeout(timer);
  }, [refresh, serverDay]);
}
