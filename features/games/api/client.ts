import { api } from '../../../core/shell/frontend/runtime/api.js';
import { useData } from '../../../core/shell/frontend/runtime/data-reads.js';
import type { GamesLibrary } from './generated/GamesLibrary.js';
import type { Introduction } from './generated/Introduction.js';
import type { WordyLeaderboard } from './generated/WordyLeaderboard.js';

// Games's endpoints, as its page calls them.

export const gamesLibraryUrl = '/api/dsp/games';
/** The games, in the library's order. */
export const useGamesLibrary = () => useData<GamesLibrary>(gamesLibraryUrl);

/** Keeps that the member has been shown how to play the game `id`, and whether it is new. */
export const introduceGame = (id: string) =>
  api<Introduction>('/api/dsp/games/introduced', { game: id });

/** Where the game `id`'s page is served, for the frame that shows it. */
export const gameFrame = (id: string) => `/api/dsp/games/frames/${id}`;

/** One of the game `id`'s own routes, called for its page: a read, or a write with `body`. */
export const callGame = (id: string, path: string, body?: unknown) =>
  api<unknown>(`/api/dsp/games/${id}/${path}`, body);

/**
 * Wordy's leaderboard: the days it counts, and every DSP's players or the member's own DSP's.
 * One period's rows stay shown until the next one's land.
 */
export const useWordyLeaderboard = (period: 'today' | 'month' | 'all', scope: 'all' | 'dsp') =>
  useData<WordyLeaderboard>(
    `/api/dsp/games/wordy/leaderboard?period=${period}&scope=${scope}`,
    0,
    undefined,
    '/api/dsp/games/wordy/leaderboard',
  );
