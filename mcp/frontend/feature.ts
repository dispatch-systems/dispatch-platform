import { createElement } from 'react';
import { Bot } from 'lucide-react';
import { component, loads } from '../../core/shell/frontend/runtime/code.js';
import type { Access, FrontendFeature } from '../../core/shell/frontend/runtime/slots.js';

// The MCP's frontend manifest, loaded up front: it stays small and loads its pages lazily.
// Its error codes are worded in its API client, which loads with its pages: only they make
// the calls that raise them.

declare module '../../core/shell/frontend/runtime/slots.js' {
  interface PlatformPages {
    agents: true;
    authorize: true;
  }
}

const loadAgents = loads(() => import('./index.js'));
const AgentsPage = component(loadAgents, (module) => module.AgentsPage);
const AuthorizePage = component(loadAgents, (module) => module.AuthorizePage);

const platformOwner = ({ session }: Access) => session.user.platformOwner;

export const feature: FrontendFeature = {
  name: 'mcp',
  routes: [
    {
      id: 'agents',
      scope: 'platform',
      label: 'Agents',
      icon: Bot,
      nav: true,
      after: 'jobs',
      permission: platformOwner,
      preload: loadAgents,
      render: () => createElement(AgentsPage),
    },
    {
      // An app asking to connect sends the owner here, signed in or not.
      id: 'authorize',
      scope: 'platform',
      label: 'Connect an app',
      parent: 'agents',
      nav: false,
      linked: true,
      permission: platformOwner,
      preload: loadAgents,
      render: () => createElement(AuthorizePage),
    },
  ],
  platformSlots: () => import('./platform-slots.js'),
};
