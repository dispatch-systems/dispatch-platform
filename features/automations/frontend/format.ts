import { addDays } from '../../../core/shell/frontend/lib/calendar.js';
import { localDate } from '../../../core/shell/frontend/lib/day.js';
import type { Channel, LastRun, TextOutcome, Word } from '../api/index.js';
import type { Reach } from './recipients.js';

// How Automations words times, days and how a run went.

export const weekdays = [
  'Sunday',
  'Monday',
  'Tuesday',
  'Wednesday',
  'Thursday',
  'Friday',
  'Saturday',
];

/** A time of day written HH:MM, as "6:00 PM". */
export function clockTime(time: string) {
  const [hour = 0, minute = 0] = time.split(':').map(Number);
  return `${((hour + 11) % 12) + 1}:${String(minute).padStart(2, '0')} ${hour < 12 ? 'AM' : 'PM'}`;
}
/** How far apart the times offered are, in minutes. */
const STEP = 15;
/** The times of day one may be sent at, as HH:MM, earliest first: every quarter hour, and `kept`,
 * a time already chosen, where it is none of them. */
export function sendTimes(kept: string) {
  const offered = Array.from({ length: (24 * 60) / STEP }, (_, index) => {
    const minutes = index * STEP;
    return `${String(Math.floor(minutes / 60)).padStart(2, '0')}:${String(minutes % 60).padStart(2, '0')}`;
  });
  return offered.includes(kept) ? offered : [...offered, kept].sort();
}

/** A day, YYYY-MM-DD, beside today in the DSP's own time: "Today", "Yesterday", "Tomorrow", else
 * as "Dec 3". */
export function dayName(day: string, zone: string, now = Date.now()) {
  const today = localDate(zone, new Date(now));
  if (day === today) return 'Today';
  if (day === addDays(today, -1)) return 'Yesterday';
  if (day === addDays(today, 1)) return 'Tomorrow';
  return new Intl.DateTimeFormat('en-US', {
    month: 'short',
    day: 'numeric',
    timeZone: 'UTC',
  }).format(new Date(`${day}T12:00:00Z`));
}
/** A day, YYYY-MM-DD, in full, as "Thursday, Dec 10". */
export const fullDay = (day: string) =>
  new Intl.DateTimeFormat('en-US', {
    weekday: 'long',
    month: 'short',
    day: 'numeric',
    timeZone: 'UTC',
  }).format(new Date(`${day}T12:00:00Z`));
/** An instant in the DSP's own time, as "Today, 6:00 PM". */
export function when(at: number, zone: string) {
  const time = new Intl.DateTimeFormat('en-US', {
    hour: 'numeric',
    minute: '2-digit',
    timeZone: zone,
  }).format(at);
  return `${dayName(localDate(zone, new Date(at)), zone)}, ${time}`;
}

export const reasons: Record<string, string> = {
  empty_message: 'Empty message',
  too_long: 'Too long',
  no_sender: 'No sender',
  no_workspace: 'No workspace',
  choose_account: 'Choose account',
  no_number: 'No phone number',
  no_profile: 'No matching profile',
  invalid_number: 'Invalid number',
  shared_number: 'Shared number',
  offboarded_number: 'Also on an offboarded profile',
  number_changed: 'Saved number unavailable',
  invalid_message: 'Invalid message',
  incomplete: 'Week unpublished or empty',
  rescheduled: 'Schedule changed',
  no_account: 'No Slack match',
  ambiguous_account: 'Multiple accounts',
  workspace_off: 'Workspace unavailable',
  phones_offline: 'Phone offline',
  waiting_for_phone: 'Waiting for phone',
  phone_slowed: 'SMS slowed',
  slack_slowed: 'Slack slowed',
  phones_removed: 'Phone removed',
  too_late: 'Expired',
  sms_too_long: 'SMS too long',
  slack_refused: 'Slack refused',
  communications_off: 'Messaging off',
  missed: 'Dispatch was down',
  schedules_off: 'Schedules is off',
  phone_off: 'Dispatch Phone is off',
  no_phone: 'Its phone was removed',
  schedule_not_read: 'Schedule not read',
  turned_off: 'Switched off',
  connection_required: 'Amazon not connected',
  shifts_station_required: 'Station not set',
  shifts_abbreviation_required: 'Station not set',
};
export const channels: Record<Channel, string> = {
  slack: 'Slack',
  sms: 'SMS',
  fallback: 'SMS fallback',
};
/** How someone is reached, or why they are skipped. */
export const reachText = ({ channel, skipped }: Reach) =>
  channel ? channels[channel] : (reasons[skipped] ?? skipped);
type Summary = Omit<LastRun, 'day'>;
export function went(run: Summary) {
  if (run.status === 'reading') return 'Reading the schedule';
  if (run.status === 'skipped')
    return 'Not sent · ' + (reasons[run.reason ?? ''] ?? 'Could not run');
  if (!run.total) return 'Nobody scheduled';
  const waiting = run.asked - run.sent - run.delivered - run.failed;
  return [
    run.delivered && run.delivered + ' delivered',
    run.sent && run.sent + ' sent',
    waiting && waiting + ' pending',
    run.failed && run.failed + ' failed',
    run.total > run.asked && run.total - run.asked + ' skipped',
  ]
    .filter(Boolean)
    .join(' · ');
}
export const amiss = (run: Summary) =>
  run.status === 'skipped' || run.failed > 0 || run.asked < run.total;

export const outcomes: Record<TextOutcome, { label: string; tone: 'ok' | 'bad' | 'wait' }> = {
  waiting: { label: 'Waiting', tone: 'wait' },
  sending: { label: 'Sending', tone: 'wait' },
  sent: { label: 'Sent', tone: 'ok' },
  delivered: { label: 'Delivered', tone: 'ok' },
  failed: { label: 'Not sent', tone: 'bad' },
  no_number: { label: 'No phone number', tone: 'bad' },
  refused: { label: 'Not sent', tone: 'bad' },
  unknown: { label: 'Unknown', tone: 'wait' },
};

/** A message in parts: what's written, and each word it holds, as `{first_name}`, that `words`
 * names. */
export function parts(message: string, words: readonly Word[]) {
  const found: (string | Word)[] = [];
  let rest = message;
  for (;;) {
    const match = /\{([a-z_]+)\}/.exec(rest);
    const word = match && words.find((each) => each.id === match[1]);
    if (!match) break;
    const end = match.index + match[0].length;
    if (word) found.push(rest.slice(0, match.index), word);
    else found.push(rest.slice(0, end));
    rest = rest.slice(end);
  }
  found.push(rest);
  return found.filter((part) => part !== '');
}
