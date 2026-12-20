import type { DailyWord } from '../../../api/generated/DailyWord.js';
import type { DailyWordMark } from '../../../api/generated/DailyWordMark.js';

// What Daily Word's board and keyboard show of a day, apart from drawing it.

export const LETTERS = 5;
export const KEYS = ['qwertyuiop', 'asdfghjkl', 'zxcvbnm'] as const;

const rank: Record<DailyWordMark, number> = { absent: 0, elsewhere: 1, right: 2 };

/** What is known of each guessed letter: the most any guess has shown of it. */
export function letterMarks(day: Pick<DailyWord, 'guesses'>) {
  const known = new Map<string, DailyWordMark>();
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
