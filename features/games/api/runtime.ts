import { z } from 'zod/mini';
import { count, text, type Replies } from '../../../core/foundation/api/runtime.js';
import type { GamesLibrary } from './generated/GamesLibrary.js';
import type { Introduction } from './generated/Introduction.js';
import type { Huey } from './generated/Huey.js';
import type { Wordy } from './generated/Wordy.js';
import type { GameLeaderboard } from './generated/GameLeaderboard.js';
import type { HubTicket } from './generated/HubTicket.js';
import type { HubToday } from './generated/HubToday.js';

const library = z.object({
  games: z.array(
    z.object({
      id: text,
      name: text,
      introduced: z.boolean(),
      progress: z.nullable(count.check(z.lte(100))),
    }),
  ),
}) satisfies z.ZodMiniType<GamesLibrary>;
const introduction = z.object({ first: z.boolean() }) satisfies z.ZodMiniType<Introduction>;
const word = text.check(z.regex(/^[a-z]{5}$/));
const guess = z.object({
  word,
  marks: z
    .array(z.enum(['right', 'elsewhere', 'absent']))
    .check(z.refine((marks) => marks.length === 5)),
});
const date = text.check(
  z.refine((value) => {
    if (!/^\d{4}-\d{2}-\d{2}$/.test(value)) return false;
    const date = new Date(value);
    return Number.isFinite(date.getTime()) && date.toISOString().startsWith(value);
  }),
);
const day = z
  .object({
    day: date,
    number: count,
    resetsAt: count,
    result: z.nullable(z.object({ points: count, streak: count, rank: z.nullable(count) })),
    limit: z.literal(6),
    guesses: z.array(guess).check(z.maxLength(6)),
    outcome: z.enum(['playing', 'solved', 'missed']),
    answer: z.nullable(word),
  })
  .check(
    z.refine(({ guesses, outcome, answer, limit, result }) => {
      if (outcome === 'playing')
        return answer === null && result === null && guesses.length < limit;
      if (!answer || !result) return false;
      return outcome === 'solved' ? guesses.at(-1)?.word === answer : guesses.length === limit;
    }),
  ) satisfies z.ZodMiniType<Wordy>;

const hex = text.check(z.regex(/^[A-F0-9]{6}$/));
const huey = z
  .object({
    day: date,
    number: count,
    resetsAt: count,
    name: z.nullable(text),
    rounds: z
      .array(
        z.object({
          name: text,
          guess: hex,
          target: hex,
          points: count.check(z.lte(100)),
          reported: z.boolean(),
        }),
      )
      .check(z.maxLength(5)),
    result: z.nullable(z.object({ streak: count, rank: z.nullable(count) })),
  })
  .check(
    z.refine(({ rounds, name, result }) =>
      rounds.length === 5 ? name === null && result !== null : !!name && result === null,
    ),
  ) satisfies z.ZodMiniType<Huey>;

const leaderboard = z.object({
  mine: z.object({ streak: count, bestStreak: count, played: count, points: count }),
  rows: z.array(
    z.object({
      rank: count,
      name: text,
      dsp: text,
      points: count,
      streak: count,
      you: z.boolean(),
    }),
  ),
}) satisfies z.ZodMiniType<GameLeaderboard>;

const hubToday = z.object({
  games: z.array(
    z.object({
      id: text,
      name: text,
      color: text,
      cover: text,
      progress: count.check(z.lte(100)),
    }),
  ),
  rank: z.nullable(count),
  of: count,
}) satisfies z.ZodMiniType<HubToday>;
const hubTicket = z.object({ ticket: text }) satisfies z.ZodMiniType<HubTicket>;

export const replies: Replies = (route, method) => {
  if (method === 'GET') {
    if (route === '/api/dsp/games') return library;
    if (route === '/api/dsp/games/today') return hubToday;
    if (route === '/api/dsp/games/huey/today') return huey;
    if (route === '/api/dsp/games/wordy/today') return day;
    if (/^\/api\/dsp\/games\/[^/]+\/leaderboard$/.test(route)) return leaderboard;
  } else {
    if (route === '/api/dsp/games/introduced') return introduction;
    if (route === '/api/dsp/games/ticket' || route === '/api/platform/games/ticket')
      return hubTicket;
    if (route === '/api/dsp/games/huey/guess') return huey;
    if (route === '/api/dsp/games/wordy/guess') return day;
  }
  return undefined;
};
