import { createElement } from 'react';
import { FolderInput } from 'lucide-react';
import { component, loads } from '../../../../../core/shell/frontend/runtime/code.js';
import type { DspView } from '../../../../../core/accounts/api/index.js';
import { can } from '../../../../../core/shell/frontend/runtime/permissions.js';
import { offered } from '../../../../../core/shell/frontend/runtime/exposes.js';
import type {
  ConnectionIntegration,
  ConnectionSection,
} from '../../../../../core/shell/frontend/runtime/slots.js';

// Import Files, Slack's own integration, as Slack's manifest declares it: its card under a
// workspace's Integrations, which says what it does for members who don't know, and its section,
// listed under Integrations while it's on. Both show only while something keeps the DSP's files
// (what a feature exposes as `files`), the section only to those who see where they're kept. Its
// screens, and what its card says, load with the workspace's page.

const loadPage = loads(() => import('../../../frontend/page.js'));
const ImportFilesSection = component(loadPage, (module) => module.ImportFilesSection);
const ImportSummary = component(loadPage, (module) => module.ImportSummary);

/** Its ID, as the backend declares it. */
export const IMPORT_FILES = 'slack.import_files';

/** Where the DSP keeps its files, while something does. */
const store = (view: DspView | undefined) => offered('files', view);

export const importFiles: ConnectionIntegration = {
  connection: 'slack',
  id: IMPORT_FILES,
  label: 'Import Files',
  icon: FolderInput,
  byline: (view) => {
    const kept = store(view);
    return kept && `Saves to ${kept.name}`;
  },
  words: () => loadPage().then((module) => module.importFilesWords),
  order: 10,
  visible: (view) => Boolean(store(view)),
  summary: ({ view, account }) => view && createElement(ImportSummary, { view, team: account }),
};

export const importFilesSection: ConnectionSection = {
  connection: 'slack',
  id: 'import-files',
  label: 'Import Files',
  icon: FolderInput,
  order: 30,
  integration: IMPORT_FILES,
  visible: (view) => {
    const kept = store(view);
    return Boolean(kept && can(view, kept.permission));
  },
  render: (context) => createElement(ImportFilesSection, context),
};
