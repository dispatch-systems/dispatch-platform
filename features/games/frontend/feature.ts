import { createElement, lazy } from 'react';
import { Gamepad2 } from 'lucide-react';
import { path } from '../../../core/shell/frontend/runtime/data-policy.js';
import { can } from '../../../core/shell/frontend/runtime/permissions.js';
import type { FrontendFeature } from '../../../core/shell/frontend/runtime/slots.js';
import { gamesLibraryUrl, introducedUrl } from '../api/client.js';

// Games's frontend manifest, loaded up front: it stays small and loads the rest lazily.

declare module '../../../core/shell/frontend/runtime/slots.js' {
  interface DspPages {
    games: true;
  }
}

const loadPage = () => import('./index.js');
const GamesPage = lazy(() => loadPage().then((module) => ({ default: module.GamesPage })));

export const feature: FrontendFeature = {
  name: 'games',
  replies: () => import('../api/runtime.js'),
  cache: {
    // A turn changes its own game's boards; only being shown how to play changes the library.
    write: (write, url) => {
      if (!write.startsWith('/api/dsp/games/')) return undefined;
      if (path(write) === introducedUrl) return path(url) === gamesLibraryUrl;
      return url.startsWith(write.slice(0, write.lastIndexOf('/') + 1));
    },
  },
  routes: [
    {
      id: 'games',
      scope: 'dsp',
      label: 'Games',
      icon: Gamepad2,
      nav: true,
      feature: 'games',
      permission: ({ view }) => can(view, 'games.play'),
      preload: loadPage,
      prefetch: ({ view, warm }) => {
        if (can(view, 'games.play')) warm([gamesLibraryUrl]);
      },
      render: ({ view }) => createElement(GamesPage, { key: view.token, view }),
    },
  ],
};
