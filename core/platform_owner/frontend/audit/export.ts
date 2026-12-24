import type { AuditEvent } from '../../api/index.js';
import { areas } from './areas.js';
import { exactTime } from './times.js';
import { changeText, edits, failure, notes, plain, sentence, unsaidDetail } from './wording.js';

export const exportHeader = ['Time', 'Person', 'DSP', 'Area', 'Event', 'Details', 'Action'];

/** An event as its line in the exported file, a cell for each of `exportHeader`. */
export const exportRow = (event: AuditEvent, timeZone: string) => [
  exactTime(event.at, timeZone),
  event.actorName,
  event.dspName ?? '',
  areas.find(([id]) => id === event.area)?.[1] ?? '',
  plain(sentence(event)),
  [...notes(event, false), ...edits(event).map(changeText), unsaidDetail(event), failure(event)]
    .filter(Boolean)
    .join('; '),
  event.action,
];
