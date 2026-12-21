import type { Wordy } from '../../../api/generated/Wordy.js';
import type { WordyMark } from '../../../api/generated/WordyMark.js';

// What Wordy's board and keyboard show of a day, apart from drawing it.

export const LETTERS = 5;
export const KEYS = ['qwertyuiop', 'asdfghjkl', 'zxcvbnm'] as const;

const rank: Record<WordyMark, number> = { absent: 0, elsewhere: 1, right: 2 };

/** What is known of each guessed letter: the most any guess has shown of it. */
export function letterMarks(day: Pick<Wordy, 'guesses'>) {
  const known = new Map<string, WordyMark>();
  for (const guess of day.guesses)
    guess.marks.forEach((mark, at) => {
      const letter = guess.word[at]!;
      const before = known.get(letter);
      if (!before || rank[mark] > rank[before]) known.set(letter, mark);
    });
  return known;
}

/** What `typed` becomes when `key` is pressed: a letter added while there's room, or the last
 * one taken back. */
export function typing(typed: string, key: string) {
  if (key === 'Backspace') return typed.slice(0, -1);
  return /^[a-zA-Z]$/.test(key) && typed.length < LETTERS ? typed + key.toLowerCase() : typed;
}

/** The next midnight comes from the server, including 23- and 25-hour days. */
export function remaining(reset: number, now: number) {
  const seconds = Math.max(0, Math.ceil((reset - now) / 1000));
  return [Math.floor(seconds / 3600), Math.floor(seconds / 60) % 60, seconds % 60]
    .map((part) => String(part).padStart(2, '0'))
    .join(':');
}

/** Only the marks leave the board. No letters, names or DSP identifiers. */
export function shareResult(day: Wordy, contrast: boolean) {
  if (!day.result) return '';
  const symbols = contrast
    ? { right: '🟦', elsewhere: '🟠', absent: '➖' }
    : { right: '🟩', elsewhere: '🟨', absent: '⬛' };
  const grid = day.guesses
    .map(({ marks }) => marks.map((mark) => symbols[mark]).join(''))
    .join('\n');
  const used = day.outcome === 'solved' ? day.guesses.length : 'X';
  return `Wordy #${day.number} · ${used}/${day.limit}\n\n${grid}\n\n🔥 ${day.result.streak}-day streak`;
}
