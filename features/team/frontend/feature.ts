import { createElement } from 'react';
import { Users } from 'lucide-react';
import { component, loads } from '../../../core/shell/frontend/runtime/code.js';
import type { DspView } from '../../../core/accounts/api/index.js';
import { begins } from '../../../core/shell/frontend/runtime/data-policy.js';
import { can } from '../../../core/shell/frontend/runtime/permissions.js';
import type { FrontendFeature } from '../../../core/shell/frontend/runtime/slots.js';

declare module '../../../core/shell/frontend/runtime/slots.js' {
  interface DspPages {
    team: true;
  }
}

const load = loads(() => import('./index.js'));
const TeamPage = component(load, (module) => module.TeamPage);
const manages = (view?: DspView) =>
  can(view, 'members.invite') || can(view, 'members.manage') || can(view, 'roles.manage');

export const feature: FrontendFeature = {
  name: 'team',
  routes: [
    {
      id: 'team',
      scope: 'dsp',
      label: 'Team & Roles',
      icon: Users,
      nav: true,
      tabs: true,
      permission: ({ view }) => manages(view),
      preload: load,
      render: ({ view, reopen }) => createElement(TeamPage, { view, reopen }),
      prefetch: ({ view, warm }) => {
        if (manages(view)) warm(['/api/dsp/members', '/api/dsp/roles']);
      },
    },
  ],
  platformSlots: () => import('./platform-slots.js'),
  cache: {
    write: (write, url) => {
      const team = ['/api/dsp/members', '/api/dsp/roles', '/api/dsp/invitations'];
      return begins(write, ...team) ? begins(url, ...team) : undefined;
    },
  },
};
