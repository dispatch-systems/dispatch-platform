import { createElement } from 'react';
import { NotebookText } from 'lucide-react';
import { component, loads } from '../../../../../core/shell/frontend/runtime/code.js';
import type { DspView } from '../../../../../core/accounts/api/index.js';
import { can } from '../../../../../core/shell/frontend/runtime/permissions.js';
import { offered } from '../../../../../core/shell/frontend/runtime/exposes.js';
import type {
  ConnectionIntegration,
  ConnectionSection,
} from '../../../../../core/shell/frontend/runtime/slots.js';

// Sync Canvases, Slack's own integration, as Slack's manifest declares it: its card under a
// workspace's Integrations, which says what it does for members who don't know, and its section,
// listed under Integrations while it's on. Both show only while something keeps the DSP's files
// (what a feature exposes as `files`), the section only to those who see where they're kept. Its
// screens, and what its card says, load with the workspace's page.

const loadPage = loads(() => import('../../../frontend/page.js'));
const SyncCanvasesSection = component(loadPage, (module) => module.SyncCanvasesSection);
const CanvasSummary = component(loadPage, (module) => module.CanvasSummary);

/** Its ID, as the backend declares it. */
export const SYNC_CANVASES = 'slack.sync_canvases';

/** Where the DSP keeps its files, while something does. */
const store = (view: DspView | undefined) => offered('files', view);

export const syncCanvases: ConnectionIntegration = {
  connection: 'slack',
  id: SYNC_CANVASES,
  label: 'Sync Canvases',
  icon: NotebookText,
  byline: (view) => {
    const kept = store(view);
    return kept && `Saves to ${kept.name}`;
  },
  words: () => loadPage().then((module) => module.syncCanvasesWords),
  order: 20,
  visible: (view) => Boolean(store(view)),
  summary: ({ view, account }) => view && createElement(CanvasSummary, { view, team: account }),
};

export const syncCanvasesSection: ConnectionSection = {
  connection: 'slack',
  id: 'sync-canvases',
  label: 'Sync Canvases',
  icon: NotebookText,
  order: 40,
  integration: SYNC_CANVASES,
  visible: (view) => {
    const kept = store(view);
    return Boolean(kept && can(view, kept.permission));
  },
  render: (context) => createElement(SyncCanvasesSection, context),
};
