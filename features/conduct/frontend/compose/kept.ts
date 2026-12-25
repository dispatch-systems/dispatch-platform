import {
  dropUnfinished,
  readUnfinished,
} from '../../../../core/shell/frontend/runtime/unfinished.js';
import { emptyDraft, filledOf, type Draft, type Filled } from './draft.js';

// A new writeup not saved yet, as the browser's tab keeps it: the text and the driver's code,
// never their name.

/** A writeup being written, and what each part of it was last filled with. */
export type Writing = { draft: Draft; before: Filled };

/** `writing` as it's kept: with no date while it's still the one it started with. */
export const keptText = ({ draft, before }: Writing, start: Draft) =>
  JSON.stringify({
    draft: { ...draft, writtenOn: draft.writtenOn === start.writtenOn ? '' : draft.writtenOn },
    before,
  });

/** Whether `value` has every part `like` has, each a text. */
const hasParts = <T extends object>(value: unknown, like: T): value is T =>
  typeof value === 'object' &&
  value !== null &&
  Object.keys(like).every((part) => typeof (value as Record<string, unknown>)[part] === 'string');

/** The writeup kept at `key`, dated as `start` unless a date was chosen; dropped if unreadable. */
export function readKept(key: string, start: Draft): Writing | undefined {
  const text = readUnfinished(key);
  if (text === undefined) return undefined;
  const empty = emptyDraft('');
  try {
    const { draft, before } = JSON.parse(text) as Record<keyof Writing, unknown>;
    if (hasParts(draft, empty) && hasParts(before, filledOf(empty)))
      return { draft: { ...draft, writtenOn: draft.writtenOn || start.writtenOn }, before };
  } catch {
    // Unreadable, it's dropped below.
  }
  dropUnfinished(key);
  return undefined;
}
