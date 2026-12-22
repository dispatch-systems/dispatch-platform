import type { Vault } from '../../../api/generated/Vault.js';

export const blank = '----';
const key = (day: Vault) => 'games.vault.' + day.draftKey;

// Only restore unfinished typing for this player's current attempt.
export function draft(day: Vault): string {
  if (day.answer) return blank;
  try {
    const [date, turn, code] = localStorage.getItem(key(day))?.split(':') ?? [];
    if (date === day.day && turn === String(day.guesses.length) && code && /^[0-9-]{4}$/.test(code))
      return code;
  } catch {
    // Browser storage is optional.
  }
  return blank;
}

export function remember(day: Vault, code: string) {
  try {
    if (day.answer || code === blank) localStorage.removeItem(key(day));
    else localStorage.setItem(key(day), [day.day, day.guesses.length, code].join(':'));
  } catch {
    // The game still works when browser storage is unavailable.
  }
}
