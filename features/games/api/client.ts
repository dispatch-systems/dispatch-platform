import { useCallback } from 'react';
import { performancePolicy } from '../../../core/shell/frontend/lib/performance-policy.js';
import { api } from '../../../core/shell/frontend/runtime/api.js';
import { useCachedData, useData } from '../../../core/shell/frontend/runtime/data-reads.js';
import type { GamesLibrary } from './generated/GamesLibrary.js';
import type { Introduction } from './generated/Introduction.js';
import type { GameLeaderboard } from './generated/GameLeaderboard.js';
import type { HubTicket } from './generated/HubTicket.js';
import type { HubToday } from './generated/HubToday.js';
import {
  gamesLibraryUrl,
  hubTicketUrl,
  hubTodayUrl,
  introducedUrl,
  platformHubTicketUrl,
} from './urls.js';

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
  game: string,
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

/** The member's own statistics in `game`, as its `stats` route gives them. */
export const useGameStats = <T>(game: string, revision: number) =>
  useData<T>(`/api/dsp/games/${game}/stats`, 0, String(revision));

/** What signs the member in at the games hub, once, and the platform owner as its administrator. */
export const hubTicket = () => api<HubTicket>(hubTicketUrl, {});
export const platformHubTicket = () => api<HubTicket>(platformHubTicketUrl, {});

/** How the member's day at the games hub goes, and their DSP's. */
export const useHubToday = () => useCachedData<HubToday>(hubTodayUrl);
