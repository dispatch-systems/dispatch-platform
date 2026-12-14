import { Clock, Image, Mail, MessageSquareOff } from 'lucide-react';
import type { IntegrationWords } from '../../../../../core/shell/frontend/runtime/slots.js';

// What Import Files says of itself, on its card and before it's switched.

export const importFilesWords: IntegrationWords = {
  description:
    'Saves files and photos posted in Slack channels to folders. Messages are never saved.',
  steps: [
    'Join the channel in Channels',
    'Link it to a folder in Import Files',
    'New files posted there, up to 100 MB each, are saved to that folder',
  ],
  sees: [
    { icon: Image, text: 'Files and photos posted in linked channels' },
    { icon: Mail, text: "Members' email addresses, to show who posted each file" },
    { icon: MessageSquareOff, text: 'Never messages' },
  ],
  turningOn: [
    { text: 'Files and photos posted in the channels you link are saved' },
    { text: 'Only new files, from when a channel is linked' },
    { text: "Dispatch reads members' email addresses to show who posted each file" },
    { icon: MessageSquareOff, text: 'Messages are never saved' },
  ],
  turningOff: [
    { text: 'Files already saved stay where they are' },
    { text: "Linked channels and their folders are kept for when it's turned back on" },
    { icon: Clock, text: "Files posted while it's off aren't saved" },
  ],
};
