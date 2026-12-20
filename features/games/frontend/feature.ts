import { createElement, lazy } from 'react';
import { Gamepad2 } from 'lucide-react';
import { can } from '../../../core/shell/frontend/runtime/permissions.js';
import type { FrontendFeature } from '../../../core/shell/frontend/runtime/slots.js';
import { gamesLibraryUrl } from '../api/client.js';
import type { Introduced } from '../api/generated/Introduced.js';

// Games's frontend manifest, loaded up front: it stays small and loads the rest lazily.

declare module '../../../core/shell/frontend/runtime/slots.js' {
  interface DspPages {
    games: true;
  }
}

declare module '../../../core/shell/frontend/runtime/preferences.js' {
  interface Preferences {
    'games.introduced': Introduced;
  }
}

const loadPage = () => import('./index.js');
const GamesPage = lazy(() => loadPage().then((module) => ({ default: module.GamesPage })));

export const feature: FrontendFeature = {
  name: 'games',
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
      render: ({ view }) => createElement(GamesPage, { key: view.token, view }),
      prefetch: ({ view, warm }) => {
        if (can(view, 'games.play')) warm([gamesLibraryUrl]);
      },
    },
  ],
};
