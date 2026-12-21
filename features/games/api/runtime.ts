import { z } from 'zod/mini';
import { count, type Replies } from '../../../core/foundation/api/runtime.js';
import type { GamesLibrary } from './generated/GamesLibrary.js';
import type { Introduction } from './generated/Introduction.js';
import type { Wordy } from './generated/Wordy.js';
import type { WordyLeaderboard } from './generated/WordyLeaderboard.js';

const library = z.object({
  games: z.array(z.object({ id: z.string(), name: z.string(), introduced: z.boolean() })),
}) satisfies z.ZodMiniType<GamesLibrary>;
const introduction = z.object({ first: z.boolean() }) satisfies z.ZodMiniType<Introduction>;
const word = z.string().check(z.regex(/^[a-z]{5}$/));
const guess = z.object({
  word,
  marks: z.array(z.enum(['right', 'elsewhere', 'absent'])).check(z.length(5)),
});
const day = z
  .object({
    day: z.iso.date(),
    limit: z.literal(6),
    guesses: z.array(guess).check(z.maxLength(6)),
    outcome: z.enum(['playing', 'solved', 'missed']),
    answer: z.nullable(word),
  })
  .check(
    z.refine(({ guesses, outcome, answer, limit }) => {
      if (outcome === 'playing') return answer === null && guesses.length < limit;
      if (!answer) return false;
      return outcome === 'solved' ? guesses.at(-1)?.word === answer : guesses.length === limit;
    }),
  ) satisfies z.ZodMiniType<Wordy>;

const leaderboard = z.object({
  mine: z.object({ streak: count, bestStreak: count, played: count, points: count }),
  rows: z.array(
    z.object({
      rank: count,
      name: z.string(),
      dsp: z.string(),
      points: count,
      streak: count,
      you: z.boolean(),
    }),
  ),
}) satisfies z.ZodMiniType<WordyLeaderboard>;

export const replies: Replies = (route, method) => {
  if (method === 'GET') {
    if (route === '/api/dsp/games') return library;
    if (route === '/api/dsp/games/wordy/today') return day;
    if (route === '/api/dsp/games/wordy/leaderboard') return leaderboard;
  } else {
    if (route === '/api/dsp/games/introduced') return introduction;
    if (route === '/api/dsp/games/wordy/guess') return day;
  }
  return undefined;
};
