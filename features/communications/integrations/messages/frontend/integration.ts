import { MessagesSquare } from 'lucide-react';
import type { ConnectionIntegration } from '../../../../../core/shell/frontend/runtime/slots.js';

// Communications' card under a workspace's Integrations. It's on from the start in every
// workspace; switched off there, Slack answers what's written to the app itself. What the card
// says loads when a workspace's Integrations open.

/** Its ID, as the backend declares it. */
export const MESSAGES = 'communications.messages';

export const messages: ConnectionIntegration = {
  connection: 'slack',
  id: MESSAGES,
  label: 'Dispatch Phone',
  icon: MessagesSquare,
  words: () => import('./words.js').then((module) => module.words),
  order: 30,
};
