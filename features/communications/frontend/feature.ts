import { createElement, lazy } from 'react';
import { MessagesSquare } from 'lucide-react';
import { begins, path } from '../../../core/shell/frontend/runtime/data-policy.js';
import { can } from '../../../core/shell/frontend/runtime/permissions.js';
import type { FrontendFeature } from '../../../core/shell/frontend/runtime/slots.js';
import { messages } from '../integrations/messages/frontend/integration.js';

declare module '../../../core/shell/frontend/runtime/slots.js' {
  interface DspPages {
    communications: true;
  }
}

// Communications' frontend manifest, loaded up front: it stays small and loads the rest lazily.

const load = () => import('./index.js');
const CommunicationsPage = lazy(() =>
  load().then((module) => ({ default: module.CommunicationsPage })),
);
const loadDisplay = () => import('./display/DisplaySettings.js');
const DisplaySettings = lazy(() =>
  loadDisplay().then((module) => ({ default: module.DisplaySettings })),
);
const loadQuickReplies = () => import('./replies/QuickRepliesSettings.js');
const QuickRepliesSettings = lazy(() =>
  loadQuickReplies().then((module) => ({ default: module.QuickRepliesSettings })),
);
const loadPhones = () => import('./texting/phone/PhonesCard.js');
const PhonesCard = lazy(() => loadPhones().then((module) => ({ default: module.PhonesCard })));

const addresses = ['/api/dsp/communications', '/api/dsp/dispatch-phone'];
const here = (path: string) => addresses.some((base) => begins(path, base));
// A message sent or sent again, and a conversation or group marked done. A photo added to a
// message isn't here: an upload reads nothing again, whatever the rule says.
const answering = /\/(?:conversations|groups)\/[^/]+\/(?:messages(?:\/[^/]+\/retry)?|done)$/;

export const feature: FrontendFeature = {
  name: 'communications',
  routes: [
    {
      id: 'communications',
      formerly: ['dispatch-phone'],
      scope: 'dsp',
      label: 'Dispatch Phone',
      icon: MessagesSquare,
      // How many conversations wait on an answer.
      badge: { load: () => import('./badge.js').then((module) => module.WaitingCount) },
      nav: true,
      // The list and the conversation open scroll within it.
      fills: true,
      feature: 'communications',
      permission: ({ view }) => can(view, 'communications.use'),
      preload: load,
      render: ({ session, view }) =>
        createElement(CommunicationsPage, { view, user: session.user.id }),
    },
  ],
  // How the page looks to each member, their own, on Settings' Display page; and the DSP's
  // quick replies, on its own page.
  settingsSections: [
    {
      id: 'communications.display',
      load: loadDisplay,
      render: ({ view, refresh }) => view && createElement(DisplaySettings, { view, refresh }),
      prefetch: () => ['/api/dsp/settings'],
    },
    {
      id: 'communications.quick_replies',
      load: loadQuickReplies,
      render: () => createElement(QuickRepliesSettings),
      prefetch: () => ['/api/dsp/communications/quick-replies'],
    },
  ],
  // Alerts the member to new messages on every page, as they chose in Message display, and a
  // banner atop every page while one of the DSP's phones is down.
  watchers: [
    {
      id: 'communications.alerts',
      visible: ({ view }) => can(view, 'communications.use'),
      load: () => import('./alerts/MessageAlerts.js').then((module) => module.MessageAlerts),
    },
    {
      id: 'communications.phones',
      visible: ({ view }) => can(view, 'communications.use'),
      load: () => import('./texting/PhonesDown.js').then((module) => module.PhonesDown),
    },
  ],
  // The DSP's dispatch phones, on Settings' Connections, for those who manage them or all its
  // connections.
  connectionPieces: [
    {
      id: 'phones',
      section: 'dsp',
      order: 100,
      visible: (view) => can(view, 'connections.manage') || can(view, 'phones.manage'),
      // Managing the DSP's phones alone shows it, as managing all its connections does.
      others: (view) => can(view, 'phones.manage'),
      reads: ['/api/dsp/communications/phones'],
      load: loadPhones,
      render: ({ view }) => view && createElement(PhonesCard, { view }),
    },
  ],
  // Its switch's icon on the DSPs page, and how its events read in the audit log.
  platformSlots: () => import('./platform-slots.js'),
  connectionIntegrations: [messages],
  // Its page waits on changes to the DSP's conversations, and who is typing in them.
  longPolls: ['/api/dsp/communications/updates'],
  // Each of its writes changes its reads, but saying who is typing, which changes none, and
  // answering, which changes how many wait alone: the page's wait brings it all else.
  cache: {
    write: (write, url) => {
      if (!here(write)) return undefined;
      if (write.endsWith('/typing')) return false;
      return here(url) && (!answering.test(write) || path(url).endsWith('/waiting'));
    },
  },
};
