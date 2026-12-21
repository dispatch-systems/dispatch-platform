import type { Vault } from '../../../api/generated/Vault.js';

export const blank = '----';
export const clear = '0000000000';
export type Draft = { code: string; notes: string };

const key = (day: Vault) => 'games.vault.' + day.draftKey;

// Only unfinished typing and personal annotations are local. Never restore a code
// from before a recorded attempt, or notes from a different day or player.
export function draft(day: Vault): Draft {
  const empty = { code: blank, notes: clear };
  if (day.answer) return empty;
  try {
    const saved = localStorage.getItem(key(day))?.split(':');
    if (!saved || saved[0] !== day.day) return empty;
    const [, turn, code, notes] = saved;
    return {
      code: turn === String(day.guesses.length) && code && /^[0-9-]{4}$/.test(code) ? code : blank,
      notes: notes && /^[012]{10}$/.test(notes) ? notes : clear,
    };
  } catch {
    return empty;
  }
}
export function remember(day: Vault, value: Draft) {
  try {
    if (day.answer) localStorage.removeItem(key(day));
    else
      localStorage.setItem(
        key(day),
        [day.day, day.guesses.length, value.code, value.notes].join(':'),
      );
  } catch {
    // The game still works when browser storage is unavailable.
  }
}
export function replace(value: string, index: number, digit: string) {
  return value.slice(0, index) + digit + value.slice(index + 1);
}
