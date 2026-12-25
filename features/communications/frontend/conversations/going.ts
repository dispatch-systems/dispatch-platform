import { useMemo, useState } from 'react';
import type { CommunicationsUpload, Message, MessageGif, Sender } from '../../api/index.js';
import { randomId } from '../../../../core/shell/frontend/lib/random-id.js';
import type { ShownFile } from '../shared/MessageBody.js';
import { byTs } from './messages.js';
import type { Opened } from './reads.js';

// What the member sends, shown as the open conversation's last message from Send until the
// server answers, reading "Sending": the pane's own, never among the conversations read
// (`reads.ts`). It goes in the same draw that shows the server's, which an update can bring
// before the answer does, and the server's takes its place as it was drawn, so its photo and
// pictures don't load again.

/** A photo as it's sent, and where the box already shows it from. */
export type GoingPhoto = CommunicationsUpload & { shown: string };

/** A message sent from the pane: as it's drawn meanwhile, and what tells the server's from those
 * already there: the ones held as Send was pressed, and the last read's first, while older ones
 * are left to read, before which none is new. Once the server answered, its ID there (`sent`). */
export type Going = {
  message: Message;
  held: ReadonlySet<string>;
  since?: Message;
  sent?: string;
};

/** What the member `sender` writes to `number`, none in Slack, as a message, until the server's
 * is there: now, but never before the conversation's last, which a phone's clock may put ahead. */
export function goingMessage(
  { text, photos, gif }: { text: string; photos: readonly GoingPhoto[]; gif?: MessageGif },
  { sender, number, after }: { sender: Sender; number: string | null; after?: Message },
): Message {
  const at = Math.max(Date.now(), after?.at ?? 0);
  return {
    id: `going:${randomId()}`,
    ts: `${at}`,
    direction: 'out',
    text,
    at,
    editedAt: null,
    inThread: false,
    sender,
    files: photos.map((photo): ShownFile => ({
      ...photo,
      status: 'kept',
      version: null,
      preview: false,
    })),
    gif: gif ?? null,
    group: null,
    status: 'waiting',
    error: null,
    number,
    moved: false,
  };
}

/** Whether `message`, the server's, is what's going: the member's own, with the same words, GIF
 * and photos, and not there as Send was pressed. */
const arrived = ({ message: going, held, since }: Going, message: Message) =>
  !held.has(message.id) &&
  (!since || byTs(message, since) > 0) &&
  message.direction === 'out' &&
  message.group === null &&
  message.sender?.userId === going.sender!.userId &&
  message.text === going.text &&
  message.gif?.slug === going.gif?.slug &&
  message.files.length === going.files.length &&
  going.files.every((file) => message.files.some((each) => each.id === file.id));

/** `messages` with what of `sends` the server's isn't there for yet, last, unless later ones are
 * left to read (`latest` false); and by the ID of each of the server's that took one's place, the
 * ID it was drawn under. */
export function withGoing(messages: readonly Message[], sends: readonly Going[], latest: boolean) {
  const drawnAs = new Map<string, string>();
  const going: Message[] = [];
  for (const send of sends) {
    const id = send.sent ?? messages.find((message) => arrived(send, message))?.id;
    if (id) drawnAs.set(id, send.message.id);
    else if (latest) going.push(send.message);
  }
  return { messages: going.length ? [...messages, ...going] : messages, drawnAs };
}

const none: readonly Message[] = [];

/** The messages of the conversation `opened` with what the pane sends in it (`withGoing`): told
 * as one goes (`begin`), which answers its ID, as the server has it (`arrive`), and as it failed
 * (`drop`). */
export function useGoing(opened: Opened | undefined, latest: boolean) {
  const [sends, setSends] = useState<readonly Going[]>([]);
  const messages = opened?.messages ?? none;
  const shown = useMemo(() => withGoing(messages, sends, latest), [messages, sends, latest]);
  const begin = (message: Message) => {
    const read = opened?.lastRead ?? none;
    const held = new Set([...messages, ...read].map((each) => each.id));
    for (const { sent } of sends) if (sent) held.add(sent);
    setSends((now) => [...now, { message, held, since: opened?.more ? read[0] : undefined }]);
    return message.id;
  };
  const arrive = (id: string, sent: string) =>
    setSends((now) => now.map((each) => (each.message.id === id ? { ...each, sent } : each)));
  const drop = (id: string) => setSends((now) => now.filter((each) => each.message.id !== id));
  return { ...shown, begin, arrive, drop };
}
