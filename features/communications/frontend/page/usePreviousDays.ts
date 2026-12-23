import { own, useLine } from '../line.js';
import { dayOf } from '../shared/format.js';
import { useRemembered } from './useRemembered.js';

/**
 * Whether Recents shows the days before today, and showing or hiding them: shown, they stay shown
 * until the day ends. Another line's Recents shows every day, with no Previous days to choose.
 */
export function usePreviousDays(remembered: string, user: string, timeZone: string, now: number) {
  const ours = own(useLine());
  const [shownOn, showOn] = useRemembered('previous-days', remembered, user);
  const today = dayOf(now, timeZone);
  return {
    previousDays: !ours || shownOn === today,
    showPreviousDays: ours ? (shown: boolean) => showOn(shown ? today : undefined) : undefined,
  };
}
