import { createElement } from 'react';
import { Zap } from 'lucide-react';
import { component, loads } from '../../../core/shell/frontend/runtime/code.js';
import { begins } from '../../../core/shell/frontend/runtime/data-policy.js';
import { can } from '../../../core/shell/frontend/runtime/permissions.js';
import type { FrontendFeature } from '../../../core/shell/frontend/runtime/slots.js';
import { automationsUrl } from '../api/urls.js';

// Automations's frontend manifest, loaded up front: it stays small and loads the rest lazily.

declare module '../../../core/shell/frontend/runtime/slots.js' {
  interface DspPages {
    automations: true;
  }
}

const loadPage = loads(() => import('./index.js'));
const AutomationsPage = component(loadPage, (module) => module.AutomationsPage);

export const feature: FrontendFeature = {
  name: 'automations',
  routes: [
    {
      id: 'automations',
      scope: 'dsp',
      label: 'Automations',
      icon: Zap,
      nav: true,
      feature: 'automations',
      permission: ({ view }) => can(view, 'automations.view'),
      preload: loadPage,
      render: ({ view }) => createElement(AutomationsPage, { key: view.token, view }),
      prefetch: ({ view, warm }) => {
        if (can(view, 'automations.view')) warm([automationsUrl]);
      },
    },
  ],
  // How its events read in the audit log.
  platformSlots: () => import('./platform-slots.js'),
  // Each of its writes changes its own reads alone.
  cache: {
    write: (write, url) =>
      begins(write, automationsUrl) ? begins(url, automationsUrl) : undefined,
  },
};
