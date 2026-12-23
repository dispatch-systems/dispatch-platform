import { createElement, lazy } from 'react';
import { Gamepad2 } from 'lucide-react';
import { path } from '../../../core/shell/frontend/runtime/data-policy.js';
import { can, platformOwner } from '../../../core/shell/frontend/runtime/permissions.js';
import { pageSource } from '../../../core/shell/frontend/runtime/site.js';
import { sizesUpTo, type FrontendFeature } from '../../../core/shell/frontend/runtime/slots.js';
import {
  gamesLibraryUrl,
  hubTicketUrl,
  hubTodayUrl,
  introducedUrl,
  platformHubTicketUrl,
} from '../api/urls.js';

// Games's frontend manifest, loaded up front: it stays small and loads the rest lazily.

declare module '../../../core/shell/frontend/runtime/slots.js' {
  interface DspPages {
    games: true;
  }
  interface PlatformPages {
    games: true;
  }
}

/** The games hub's address, on a server that has one: it is the Games page there. */
const hub = () => pageSource('games.hub');

const loadHub = () => import('./hub/HubPage.js');
const HubPage = lazy(() => loadHub().then((module) => ({ default: module.HubPage })));
const HubAdminPage = lazy(() => loadHub().then((module) => ({ default: module.HubAdminPage })));
const loadPage = () => import('./index.js');
const GamesPage = lazy(() => loadPage().then((module) => ({ default: module.GamesPage })));

export const feature: FrontendFeature = {
  name: 'games',
  replies: () => import('../api/runtime.js'),
  cache: {
    // A turn changes its own game's boards, and how far the library says its day has gone. Being
    // shown how to play changes the library alone.
    write: (write, url) => {
      // A ticket changes nothing, and what is played here nothing of the hub's.
      if ([hubTicketUrl, platformHubTicketUrl].includes(path(write))) return false;
      if (!write.startsWith('/api/dsp/games/')) return undefined;
      if (path(url) === hubTodayUrl) return false;
      if (path(url) === gamesLibraryUrl) return true;
      if (path(write) === introducedUrl) return false;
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
      preload: () => (hub() ? loadHub() : loadPage()),
      prefetch: ({ view, warm }) => {
        if (can(view, 'games.play') && !hub()) warm([gamesLibraryUrl]);
      },
      render: ({ view }) => {
        const origin = hub();
        return origin
          ? createElement(HubPage, { key: view.token, origin, view })
          : createElement(GamesPage, { key: view.token, view });
      },
    },
    {
      id: 'games',
      scope: 'platform',
      label: 'Games',
      icon: Gamepad2,
      nav: true,
      after: 'audit',
      permission: (access) => platformOwner(access) && Boolean(hub()),
      preload: loadHub,
      render: () => createElement(HubAdminPage, { origin: hub()! }),
    },
  ],
  widgets: [
    {
      id: 'games.today',
      label: 'Games',
      icon: Gamepad2,
      sizes: sizesUpTo({ columns: 4, rows: 4 }, { columns: 3, rows: 2 }),
      permission: ({ view }) => can(view, 'games.play') && Boolean(hub()),
      load: () => import('./widgets/TodayWidget.js').then((module) => module.TodayWidget),
    },
  ],
};
