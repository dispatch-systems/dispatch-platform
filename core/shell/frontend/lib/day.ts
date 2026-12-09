import { dateFormatter } from './date-format.js';

// A DSP's day as `YYYY-MM-DD`: today in its timezone.

export function localDate(timezone: string, now = new Date()) {
  return dateFormatter('en-CA', {
    timeZone: timezone,
    year: 'numeric',
    month: '2-digit',
    day: '2-digit',
  }).format(now);
}
