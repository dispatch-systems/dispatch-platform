import type {
  Correspondent,
  FileStatus,
  Message,
  Pace,
  PersonRole,
  TextStatus,
  Writing,
} from '../../api/index.js';
import { personTitles } from '../../../../core/manifest/api/generated/people-data.js';
import { dateFormatter } from '../../../../core/shell/frontend/lib/date-format.js';
import { addDays } from '../../../../core/shell/frontend/lib/calendar.js';
import { localDate } from '../../../../core/shell/frontend/lib/day.js';
import { phoneText } from '../../../../core/shell/frontend/lib/format.js';

// How the page words times, waits, files and people, in the DSP's timezone so everyone reads one
// clock.

/** "7:31 AM". */
export const clock = (at: number, timeZone: string) =>
  dateFormatter('en-US', { hour: 'numeric', minute: '2-digit', timeZone }).format(at);

/** How far back `at` is from today, in whole days, and the day it falls on. */
function daysBack(at: number, timeZone: string, now: number) {
  const day = localDate(timeZone, new Date(at));
  const today = localDate(timeZone, new Date(now));
  let back = 0;
  while (back < 7 && addDays(today, -back) !== day) back++;
  return { back, sameYear: day.slice(0, 4) === today.slice(0, 4) };
}
/** "Oct 15", with its year outside this one. */
const date = (at: number, timeZone: string, sameYear: boolean) =>
  dateFormatter('en-US', {
    month: 'short',
    day: 'numeric',
    ...(sameYear ? {} : { year: 'numeric' }),
    timeZone,
  }).format(at);

/** When a conversation's latest message was written, as its row shows it. */
export function listTime(at: number, timeZone: string, now = Date.now()) {
  const { back, sameYear } = daysBack(at, timeZone, now);
  if (back === 0) return clock(at, timeZone);
  if (back === 1) return 'Yesterday';
  if (back < 7) return dateFormatter('en-US', { weekday: 'short', timeZone }).format(at);
  return date(at, timeZone, sameYear);
}
/** The day messages were written on, above them in a conversation. */
export function dayLabel(at: number, timeZone: string, now = Date.now()) {
  const { back, sameYear } = daysBack(at, timeZone, now);
  if (back === 0) return 'Today';
  if (back === 1) return 'Yesterday';
  if (back < 7) return dateFormatter('en-US', { weekday: 'long', timeZone }).format(at);
  return date(at, timeZone, sameYear);
}
/** The day `at` falls on, to tell messages of one day from the next. */
export const dayOf = (at: number, timeZone: string) => localDate(timeZone, new Date(at));
/** The workday `day`, YYYY-MM-DD, as the line that begins it reads: "Today · Sun, Oct 25",
 * "Yesterday · Sat, Oct 24", "Fri, Oct 23", with its year outside this one. */
export function workdayLabel(day: string, timeZone: string, now = Date.now()) {
  const today = localDate(timeZone, new Date(now));
  const [year = 0, month = 1, date = 1] = day.split('-').map(Number);
  const shown = dateFormatter('en-US', {
    weekday: 'short',
    month: 'short',
    day: 'numeric',
    ...(day.slice(0, 4) === today.slice(0, 4) ? {} : { year: 'numeric' }),
    timeZone: 'UTC',
  }).format(Date.UTC(year, month - 1, date));
  if (day === today) return `Today · ${shown}`;
  if (day === addDays(today, -1)) return `Yesterday · ${shown}`;
  return shown;
}

/** How long someone has waited on an answer, as it shows, "31 min", "2 hr", "3 days", and as it's
 * read aloud, "31 minutes"; and how late that is: amber from 15 minutes, red from 30. */
export function waited(since: number, now = Date.now()) {
  const minutes = Math.max(0, Math.floor((now - since) / 60_000));
  const [count, shown, said] =
    minutes < 60
      ? [minutes, 'min', 'minute']
      : minutes < 24 * 60
        ? [Math.floor(minutes / 60), 'hr', 'hour']
        : [Math.floor(minutes / (24 * 60)), 'day', 'day'];
  const plural = count === 1 ? '' : 's';
  return {
    label: `${count} ${shown === 'day' ? shown + plural : shown}`,
    spoken: `${count} ${said}${plural}`,
    tone: minutes >= 30 ? 'late' : minutes >= 15 ? 'slow' : '',
  };
}

/** A file that isn't kept in Dispatch, by why. */
export const fileStatus: Record<Exclude<FileStatus, 'kept'>, string> = {
  waiting: 'Downloading',
  too_large: 'Too large',
  unavailable: 'Hosted elsewhere',
  failed: "Couldn't download",
  on_phone: 'On the phone',
  gone: 'No longer on the phone',
};
/** How a text Dispatch sent went, as it reads. */
export const textStatus: Record<TextStatus, string> = {
  waiting: 'Sending',
  sent: 'Sent',
  delivered: 'Delivered',
  failed: 'Not sent',
};
/** Why a text Dispatch sent failed, by the server's code for it, or as the phone's app wrote it, in
 * a few words: nothing for none, or a code the page doesn't know. */
export function whyNotSent(error: string | null) {
  if (error === null) return '';
  const known: Record<string, string> = {
    phones_offline: 'Phone offline',
    expired: 'Phone offline',
    phones_removed: 'Phone removed',
    phones_app_outdated: 'Update Relay to send GIFs',
  };
  return known[error] ?? (/^[a-z_]+$/.test(error) ? '' : error);
}
/** How a route keeps up, as it reads; on time, it's left unsaid. */
export const paceText: Record<Pace, string> = {
  behind: 'Behind',
  at_risk: 'At risk',
  done: 'Done',
};
/** A number's last four digits, which a work phone goes by. */
export const lastFour = (number: string) => number.replace(/\D/g, '').slice(-4);
/** A number as it reads beside a name, while the name doesn't say it already: none when it does. */
export function numberBeside(name: string, number: string) {
  const shown = phoneText(number);
  return name === shown ? '' : shown;
}
/** "2.4 MB". */
export function size(bytes: number) {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 ** 2) return `${Math.round(bytes / 1024)} KB`;
  return `${(bytes / 1024 ** 2).toFixed(1)} MB`;
}
/** Whether a file is a photo the page shows. */
export const isPhoto = (mime: string) => /^image\/(png|jpeg|gif|webp|avif)$/.test(mime);
/** Whether a file is a video. */
export const isVideo = (mime: string) => mime.startsWith('video/');

/** A message as a row of the list shows it: its text, else what it holds. */
export function preview(message: Pick<Message, 'text' | 'files'> & Partial<Pick<Message, 'gif'>>) {
  if (message.text.trim()) return message.text;
  if (message.gif) return 'GIF';
  const [first] = message.files;
  if (!first) return '';
  if (message.files.every((file) => isPhoto(file.mime)))
    return message.files.length > 1 ? `${message.files.length} photos` : 'Photo';
  if (message.files.every((file) => isVideo(file.mime)))
    return message.files.length > 1 ? `${message.files.length} videos` : 'Video';
  return first.name;
}

/** The identity tone someone's initials are drawn in. */
export const tone = (name: string) =>
  ['violet', 'sage', 'slate', 'steel'][
    [...name].reduce((hash, ch) => (hash * 31 + ch.codePointAt(0)!) >>> 0, 0) % 4
  ]!;

/** The letter a name is listed under, A to Z: its first, without its accent; "#" for none. */
export function letter(name: string) {
  const first = [...name.trim().normalize('NFD')][0]?.toLocaleUpperCase('en-US') ?? '';
  return /\p{L}/u.test(first) ? first : '#';
}

/** "Keisha is typing…", for those at the DSP writing in a conversation. */
export function typingNote(writing: readonly Writing[]) {
  const names = writing.map((writer) => writer.firstName);
  const who =
    names.length > 2 ? `${names.slice(0, -1).join(', ')} and ${names.at(-1)}` : names.join(' and ');
  return `${who} ${names.length > 1 ? 'are' : 'is'} typing…`;
}

/** What someone does for the DSP, as Driver Match knows them. */
const roles: Record<PersonRole, string> = {
  driver: 'Driver',
  helper: 'Helper',
  office: 'Management',
  former: 'Inactive',
  offboarded: 'Offboarded',
};
/** What someone does, as it reads: their title, else their role; nothing when unknown. */
export const roleText = ({ role, title }: Pick<Correspondent, 'role' | 'title'>) =>
  personTitles.find((t) => t.id === title)?.label ?? (role && roles[role]);
