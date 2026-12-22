import { useCallback } from 'react';
import { performancePolicy } from '../../../core/shell/frontend/lib/performance-policy.js';
import { api } from '../../../core/shell/frontend/runtime/api.js';
import { useCachedData, useData } from '../../../core/shell/frontend/runtime/data-reads.js';
import type { GamesLibrary } from './generated/GamesLibrary.js';
import type { Introduction } from './generated/Introduction.js';
import type { CategoryStats } from './generated/CategoryStats.js';
import type { VaultStats } from './generated/VaultStats.js';
import type { GameLeaderboard } from './generated/GameLeaderboard.js';
import { gamesLibraryUrl, introducedUrl } from './urls.js';

// Games's endpoints, as its page calls them.

/** The games, in the library's order. */
export const useGamesLibrary = () => useCachedData<GamesLibrary>(gamesLibraryUrl);

/** Keeps that the member has been shown how to play the game `id`, and whether it is new. */
export const introduceGame = (id: string) => api<Introduction>(introducedUrl, { game: id });

/** Where the game `id`'s page is served, for the frame that shows it. */
export const gameFrame = (id: string) => `/api/dsp/games/frames/${id}`;

/** One of the game `id`'s own routes, called for its page: a read, or a write with `body`. */
export const callGame = (id: string, path: string, body?: unknown) =>
  api<unknown>(
    `/api/dsp/games/${id}/${path}`,
    body,
    body === undefined ? undefined : AbortSignal.timeout(performancePolicy.readTimeoutMs),
  );

/**
 * A daily game's leaderboard: the days it counts, and every DSP's players or the member's own
 * DSP's. Each is kept for the `day` it was read on, as none of them outlasts it.
 */
export function useGameLeaderboard(
  game: 'wordy' | 'huey' | 'vault' | 'categories' | 'slice' | 'pin-city',
  period: 'today' | 'month' | 'all',
  scope: 'all' | 'dsp',
  day: string,
  revision: number,
) {
  const url = `/api/dsp/games/${game}/leaderboard?period=${period}&scope=${scope}`;
  const load = useCallback(
    (signal: AbortSignal) => api<GameLeaderboard>(url, undefined, signal),
    [url],
  );
  return useCachedData<GameLeaderboard>(`${url}#${day}`, 0, String(revision), load);
}

export const useVaultStats = (revision: number) =>
  useData<VaultStats>('/api/dsp/games/vault/stats', 0, String(revision));

export const useCategoryStats = (revision: number) =>
  useData<CategoryStats>('/api/dsp/games/categories/stats', 0, String(revision));
