import { Clock, Image, Mail, MessageSquareOff, PenOff } from 'lucide-react';
import type { IntegrationWords } from '../../../../../core/shell/frontend/runtime/slots.js';

// What Sync Canvases says of itself, on its card and before it's switched.

export const syncCanvasesWords: IntegrationWords = {
  description:
    'Keeps canvases from Slack channels as documents in folders, updated whenever they’re edited.',
  steps: [
    'Join the channel in Channels',
    'Link the channel, or choose its canvases, in Sync Canvases',
    'Each canvas is kept as a document there, updated within minutes of an edit',
  ],
  sees: [
    { icon: Image, text: 'Canvases in linked channels and those you choose, with their pictures' },
    { icon: Mail, text: "Members' email addresses, to show who made each canvas" },
    { icon: MessageSquareOff, text: 'Never messages' },
  ],
  turningOn: [
    { text: 'Canvases you link or choose are kept as documents, with their pictures' },
    { text: 'Each document updates within minutes of its canvas being edited' },
    { icon: PenOff, text: 'Changes made in a document are replaced by its canvas' },
    { text: "Dispatch reads members' email addresses to show who made each canvas" },
    { icon: MessageSquareOff, text: 'Messages are never saved' },
  ],
  turningOff: [
    { text: 'Documents already made stay where they are' },
    { icon: Clock, text: "They stop updating until it's turned back on" },
    { text: "Linked channels and chosen canvases are kept for when it's turned back on" },
  ],
};
