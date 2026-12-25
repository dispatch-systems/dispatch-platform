import { useMemo, useState } from 'react';
import type { CommunicationsUpload, Message, MessageGif, Sender } from '../../api/index.js';
import { randomId } from '../../../../core/shell/frontend/lib/random-id.js';
import type { ShownFile } from '../shared/MessageBody.js';
import { byTs } from './messages.js';
import type { Opened } from './reads.js';

// What the member sends, shown as the open conversation's last message from Send until the
// server's is there, reading "Sending": the pane's own, never among the conversations read
// (`reads.ts`). It goes in the same draw that shows the server's, which an update can bring
// before the answer does, and the server's takes its place as it was drawn, so its photo and
// pictures don't load again.

/** A photo as it's sent, and where the box already shows it from. */
export type GoingPhoto = CommunicationsUpload & { shown: string };

/** A message the server hasn't answered, as it's drawn meanwhile, and what tells the server's from
 * those already there: the ones held as Send was pressed, and where older ones precede the last
 * read, its first (`since`), before which none is new. */
type Unanswered = {
  message: Message;
  held: ReadonlySet<string>;
  since?: Message;
  sent?: undefined;
};
/** A message sent from the pane. Once the server answered, its ID there tells it, with when that
 * came, by the page's own clock (`sent`). */
export type Going = Unanswered | { message: Message; sent: { id: string; at: number } };

/** A place after every message's, a text's or Slack's (`byTs`). */
const LAST = '9'.repeat(24);

/** What the member `sender` writes to `number`, none in Slack, as a message, until the server's
 * is there: now, but never before the conversation's last, which a phone's clock may put ahead. */
export function goingMessage(
  { text, photos, gif }: { text: string; photos: readonly GoingPhoto[]; gif?: MessageGif },
  { sender, number, after }: { sender: Sender; number: string | null; after?: Message },
): Message {
  const at = Math.max(Date.now(), after?.at ?? 0);
  return {
    id: `going:${randomId()}`,
    ts: LAST,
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

const none: readonly Message[] = [];

/** `message` as it's sent in the conversation `opened`. */
export function begun(message: Message, opened: Opened | undefined): Unanswered {
  const read = opened?.lastRead ?? none;
  const held = new Set([...(opened?.messages ?? none), ...read].map((each) => each.id));
  const before = opened?.window ? opened.window.latestContext.previous : opened?.more;
  return { message, held, since: before ? read[0] : undefined };
}

/** Whether `message`, the server's, is what's going: the member's own, with the same words, GIF
 * and photos, and not there as Send was pressed. */
const arrived = ({ message: going, held, since }: Unanswered, message: Message) =>
  !held.has(message.id) &&
  (!since || byTs(message, since) > 0) &&
  message.direction === 'out' &&
  message.group === null &&
  message.sender?.userId === going.sender!.userId &&
  message.text === going.text &&
  message.gif?.slug === going.gif?.slug &&
  message.files.length === going.files.length &&
  going.files.every((file) => message.files.some((each) => each.id === file.id));

/** `messages`, as a read asked at `askedAt` left them, with what of `sends` the server's isn't
 * there for yet, last, unless later ones are left to read (`latest` false); by the ID of each of
 * the server's that took one's place, the ID it was drawn under; and the sends still `left` to
 * follow. An answer alone doesn't put the server's there: one stamped before the last message, as
 * a phone's clock ahead makes it, waits for a read asked since, and one that read doesn't hold
 * went elsewhere, or is no longer among those read. */
export function withGoing(
  messages: readonly Message[],
  sends: readonly Going[],
  { latest, askedAt }: { latest: boolean; askedAt: number },
) {
  const drawnAs = new Map<string, string>();
  const going: Message[] = [];
  const left: Going[] = [];
  const answered = new Set(sends.map(({ sent }) => sent?.id));
  for (const send of sends) {
    const theirs = messages.find((each) =>
      send.sent ? each.id === send.sent.id : !answered.has(each.id) && arrived(send, each),
    );
    if (!theirs && send.sent && askedAt >= send.sent.at) continue;
    left.push(send);
    if (theirs) drawnAs.set(theirs.id, send.message.id);
    else if (latest) going.push(send.message);
  }
  return { messages: going.length ? [...messages, ...going] : messages, drawnAs, left };
}

/** The messages of the conversation `opened` with what the pane sends in it (`withGoing`): told
 * as one goes (`begin`), which answers its ID, as the server answers (`arrive`), and as it failed
 * (`drop`). */
export function useGoing(opened: Opened | undefined, latest: boolean) {
  const [sends, setSends] = useState<readonly Going[]>([]);
  const messages = opened?.messages ?? none;
  const askedAt = opened?.askedAt ?? 0;
  const { left, ...shown } = useMemo(
    () => withGoing(messages, sends, { latest, askedAt }),
    [messages, sends, latest, askedAt],
  );
  const begin = (message: Message) => {
    setSends([...left, begun(message, opened)]);
    return message.id;
  };
  const arrive = (id: string, theirs: string) => {
    const sent = { id: theirs, at: performance.now() };
    setSends((now) =>
      now.map((each) => (each.message.id === id ? { message: each.message, sent } : each)),
    );
  };
  const drop = (id: string) => setSends((now) => now.filter((each) => each.message.id !== id));
  return { ...shown, begin, arrive, drop };
}
