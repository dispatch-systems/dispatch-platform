import { dateFormatter } from '../../../shell/frontend/lib/date-format.js';
import { localDate } from '../../../shell/frontend/lib/day.js';

/** When an event happened, to the second and with its zone, as its detail and the export give it. */
export const exactTime = (at: string, timeZone: string) =>
  dateFormatter('en-US', {
    weekday: 'short',
    month: 'short',
    day: 'numeric',
    year: 'numeric',
    hour: 'numeric',
    minute: '2-digit',
    second: '2-digit',
    timeZoneName: 'short',
    timeZone,
  }).format(new Date(at));

/** The day an event is listed under. */
export function dayLabel(at: string, timeZone: string) {
  const key = localDate(timeZone, new Date(at));
  if (key === localDate(timeZone)) return 'Today';
  if (key === localDate(timeZone, new Date(Date.now() - 86_400_000))) return 'Yesterday';
  return dateFormatter('en-US', {
    weekday: 'long',
    month: 'short',
    day: 'numeric',
    ...(key.slice(0, 4) === localDate(timeZone).slice(0, 4) ? {} : { year: 'numeric' }),
    timeZone,
  }).format(new Date(at));
}
