import { createElement } from 'react';
import { FileWarning } from 'lucide-react';
import { component, loads } from '../../../core/shell/frontend/runtime/code.js';
import { offered } from '../../../core/shell/frontend/runtime/exposes.js';
import { can } from '../../../core/shell/frontend/runtime/permissions.js';
import type { FrontendFeature } from '../../../core/shell/frontend/runtime/slots.js';
import { backupUrl, conductUrl } from '../api/urls.js';

// Conduct's frontend manifest, loaded up front: it stays small and loads the rest lazily.

declare module '../../../core/shell/frontend/runtime/slots.js' {
  interface DspPages {
    conduct: true;
  }
}

const load = loads(() => import('./index.js'));
const EmployeePage = component(
  loads(() => import('./electronic/EmployeePage.js')),
  (module) => module.EmployeePage,
);
const ConductPage = component(load, (module) => module.ConductPage);
const CategoriesSection = component(load, (module) => module.CategoriesSection);
const BackupSection = component(load, (module) => module.BackupSection);

export const feature: FrontendFeature = {
  name: 'conduct',
  publicPage: { prefix: '#notice/', render: (link) => createElement(EmployeePage, { link }) },
  routes: [
    {
      id: 'conduct',
      scope: 'dsp',
      label: 'Conduct',
      icon: FileWarning,
      nav: true,
      tabs: true,
      feature: 'conduct',
      permission: ({ view }) => can(view, 'conduct.use'),
      preload: load,
      render: ({ view }) => createElement(ConductPage, { key: view.token, view }),
      prefetch: ({ view, warm }) => {
        if (can(view, 'conduct.use')) warm([conductUrl]);
      },
    },
  ],
  // On its page of Settings: its categories, beside how long a writeup counts, and backing
  // signed copies up, only while something keeps the DSP's files (what a feature exposes as
  // `files`).
  settingsSections: [
    {
      id: 'conduct.categories',
      load,
      render: () => createElement(CategoriesSection),
      prefetch: () => [conductUrl],
    },
    {
      id: 'conduct.backup',
      load,
      render: ({ view, refresh }) => view && createElement(BackupSection, { view, refresh }),
      visible: (view) => Boolean(offered('files', view)),
      prefetch: (view) => (offered('files', view) ? [backupUrl] : []),
    },
  ],
  // How its events read in the activity log.
  platformSlots: () => import('./platform-slots.js'),
};
