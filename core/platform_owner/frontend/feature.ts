import { createElement } from 'react';
import { Building2, FlaskConical, ScrollText, Settings, UserPlus } from 'lucide-react';
import { component, loads } from '../../shell/frontend/runtime/code.js';
import { platformOwner } from '../../shell/frontend/runtime/permissions.js';
import {
  auditWording,
  loadPlatformSlots,
  platformManifests,
  type FrontendFeature,
} from '../../shell/frontend/runtime/slots.js';
import { preloadTab } from './settings/tabs.js';

declare module '../../shell/frontend/runtime/slots.js' {
  interface PlatformPages {
    dsps: true;
    'new-clients': true;
    jobs: true;
    audit: true;
    account: true;
  }
}

const loadDsps = loads(() => import('./dsps/index.js'));
// Diagnostics words each collection's runs as an owner does.
const loadDiagnostics = loads(
  () =>
    Promise.all([import('./diagnostics/index.js'), loadPlatformSlots()]).then(([module]) => module),
  platformManifests,
);
// The audit log is handed every owner's wording.
const loadAudit = loads(
  () =>
    loadPlatformSlots()
      .then(() => import('./audit/index.js'))
      .then((module) => {
        module.installWording(auditWording());
        return module;
      }),
  platformManifests,
);
// The page and the tab it opens on load together, so the page opens whole.
const loadSettings = loads(() =>
  Promise.all([import('./settings/index.js'), preloadTab()]).then(([module]) => module),
);
const loadClients = loads(() => import('./clients/index.js'));
const NewClientsPage = component(loadClients, (module) => module.NewClientsPage);
const DspsPage = component(loadDsps, (module) => module.DspsPage);
const DiagnosticsPage = component(loadDiagnostics, (module) => module.DiagnosticsPage);
const AuditPage = component(loadAudit, (module) => module.AuditPage);
const SettingsPage = component(loadSettings, (module) => module.SettingsPage);

export const feature: FrontendFeature = {
  name: 'platform_owner',
  routes: [
    {
      id: 'dsps',
      scope: 'platform',
      label: 'DSPs',
      icon: Building2,
      nav: true,
      permission: platformOwner,
      preload: loadDsps,
      render: () => createElement(DspsPage),
      prefetch: ({ session, warm }) => {
        if (session?.user.platformOwner) warm(['/api/platform/dsps', '/api/platform/troubles']);
      },
    },
    {
      id: 'new-clients',
      scope: 'platform',
      label: 'New Clients',
      icon: UserPlus,
      // How many requests are new.
      badge: { load: () => import('./clients/badge.js').then((module) => module.NewClientsCount) },
      nav: true,
      permission: platformOwner,
      preload: loadClients,
      render: () => createElement(NewClientsPage),
      prefetch: ({ session, warm }) => {
        if (session?.user.platformOwner) warm(['/api/platform/demo-requests']);
      },
    },
    {
      id: 'jobs',
      scope: 'platform',
      label: 'Diagnostics',
      icon: FlaskConical,
      nav: true,
      permission: platformOwner,
      preload: loadDiagnostics,
      render: () => createElement(DiagnosticsPage),
    },
    {
      id: 'audit',
      scope: 'platform',
      label: 'Audit log',
      icon: ScrollText,
      nav: true,
      permission: platformOwner,
      preload: loadAudit,
      render: () => createElement(AuditPage),
    },
    {
      id: 'account',
      scope: 'platform',
      label: 'Settings',
      icon: Settings,
      nav: platformOwner,
      preload: loadSettings,
      render: ({ session }) => createElement(SettingsPage, { session }),
    },
  ],
};
