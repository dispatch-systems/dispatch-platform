import { api } from '../../../core/shell/frontend/runtime/api.js';
import { useData } from '../../../core/shell/frontend/runtime/data-reads.js';
import type { GamesLibrary } from './generated/GamesLibrary.js';

// Games's endpoints, as its page calls them.

export const gamesLibraryUrl = '/api/dsp/games';
/** The games, in the library's order. */
export const useGamesLibrary = () => useData<GamesLibrary>(gamesLibraryUrl);

/** Where the game `id`'s page is served, for the frame that shows it. */
export const gameFrame = (id: string) => `/api/dsp/games/frames/${id}`;

/** One of the game `id`'s own routes, called for its page: a read, or a write with `body`. */
export const callGame = (id: string, path: string, body?: unknown) =>
  api<unknown>(`/api/dsp/games/${id}/${path}`, body);
