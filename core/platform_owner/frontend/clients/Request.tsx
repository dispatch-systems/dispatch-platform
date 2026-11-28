import { useEffect, useRef, useState } from 'react';
import { Mail, Paperclip, Trash2 } from 'lucide-react';
import type { DemoRequest, DemoStatus } from '../../api/index.js';
import { readDemoRequest, replyToDemoRequest, useDemoConversation } from '../../api/client.js';
import { deviceTimezone, time } from '../../../shell/frontend/lib/format.js';
import { useAction } from '../../../shell/frontend/runtime/useAction.js';
import { DspAvatar } from '../../../shell/frontend/ui/index.js';
import { statusLabels, statuses } from './statuses.js';

// A link that writes to `email`. The address is a visitor's own text, and a valid one may hold
// `?` or `#`: encoded, nothing in it ends the address to add a subject or someone to copy.
const mailto = (email: string) => `mailto:${encodeURIComponent(email)}`;

// What the owner has written to each request and not sent, for as long as the page is open:
// looking at another request loses none of it.
const drafts = new Map<string, string>();
// Whether the owner replies from the page, as the last conversation read said: the next request
// opens with the right foot at once.
let repliesHere: boolean | undefined;
/** How often an open conversation looks for more, in ms: sooner while a reply is being sent. */
const SETTLED = 30_000;
const SENDING = 3_000;
/** The longest reply the box takes. */
const MOST = 8000;

/**
 * One request in full: who asked, for which DSP and where it stands, then its conversation, what
 * they wrote and everything written back and forth since, with a box to reply in. `titled`
 * beside the inbox's list; a sheet names whose it is itself. Give it the request's ID as its key.
 */
export function Request({
  request,
  titled = false,
  setStatus,
  remove,
}: {
  request: DemoRequest;
  titled?: boolean;
  setStatus: (request: DemoRequest, status: DemoStatus) => void;
  /** Asks to delete it; the page confirms first. */
  remove: (request: DemoRequest) => void;
}) {
  const zone = deviceTimezone();
  const [hurried, hurry] = useState(false);
  const { data } = useDemoConversation(
    request.id,
    hurried ? SENDING : SETTLED,
    request.latest?.text,
  );
  const messages = data?.messages ?? [];
  const beingSent = messages.some((message) => message.delivery === 'sending');
  useEffect(() => hurry(beingSent), [beingSent]);
  if (data) repliesHere = data.replies;
  // Open, an answer is read.
  useEffect(() => {
    if (request.unread) void readDemoRequest(request.id).catch(() => undefined);
  }, [request.id, request.unread]);

  const [text, setText] = useState(() => drafts.get(request.id) ?? ''),
    // A reply on its way to the server, shown as written until the conversation holds it.
    [leaving, setLeaving] = useState<string>();
  const write = (written: string) => {
    setText(written);
    if (written) drafts.set(request.id, written);
    else drafts.delete(request.id);
  };
  const reply = useAction(async (written: string) => {
    setLeaving(written);
    write('');
    try {
      await replyToDemoRequest(request.id, written);
    } catch (failed) {
      // Not sent: it is back in the box, to send again.
      write(written);
      throw failed;
    } finally {
      setLeaving(undefined);
    }
  });
  const send = () => {
    const written = text.trim();
    if (written && !reply.busy) void reply.run(written);
  };
  // The newest message is the one in view.
  const body = useRef<HTMLDivElement>(null);
  useEffect(() => {
    body.current?.scrollTo({ top: body.current.scrollHeight });
  }, [messages.length, leaving]);

  const first = request.name.split(' ')[0];
  const remover = (
    <button type="button" className="client-delete" onClick={() => remove(request)}>
      <Trash2 size={15} />
      Delete
    </button>
  );
  return (
    <div className="client-request">
      <header>
        <DspAvatar name={request.dsp} />
        <div className="client-who">
          {titled && <h2>{request.name}</h2>}
          <span>
            {request.dsp} · <a href={mailto(request.email)}>{request.email}</a>
          </span>
        </div>
        <select
          aria-label="Status"
          value={request.status}
          onChange={(event) => setStatus(request, event.target.value as DemoStatus)}
        >
          {statuses.map((status) => (
            <option key={status} value={status}>
              {statusLabels[status]}
            </option>
          ))}
        </select>
      </header>
      <div className="client-body" ref={body}>
        <article>
          <header>
            <strong>{request.name}</strong>
            <small>{time(request.receivedAt, zone)}</small>
          </header>
          {request.message ? <p>{request.message}</p> : <p className="client-none">No message</p>}
        </article>
        {messages.map((message) => (
          <article key={message.id}>
            <header>
              <strong>
                {message.mine
                  ? message.author === data?.you
                    ? 'You'
                    : message.author
                  : // Their answer, by name when it came from the address they asked with.
                    message.author.toLowerCase() === request.email.toLowerCase()
                    ? request.name
                    : message.author}
              </strong>
              <small>{time(message.writtenAt, zone)}</small>
              {message.delivery === 'sending' && <small>Sending</small>}
              {message.delivery === 'failed' && <small className="client-failed">Not sent</small>}
            </header>
            <p>{message.body}</p>
            {message.attachments > 0 && (
              <small className="client-files">
                <Paperclip size={13} />
                {message.attachments === 1
                  ? '1 attachment, not kept'
                  : `${message.attachments} attachments, not kept`}
              </small>
            )}
          </article>
        ))}
        {leaving && (
          <article>
            <header>
              <strong>You</strong>
              <small>Sending</small>
            </header>
            <p>{leaving}</p>
          </article>
        )}
      </div>
      {repliesHere ? (
        <form
          className="client-compose"
          onSubmit={(event) => {
            event.preventDefault();
            send();
          }}
        >
          <textarea
            aria-label={`Reply to ${first}`}
            placeholder={`Reply to ${first}`}
            rows={3}
            maxLength={MOST}
            value={text}
            onChange={(event) => write(event.target.value)}
            onKeyDown={(event) => {
              if (event.key === 'Enter' && (event.metaKey || event.ctrlKey)) send();
            }}
          />
          <div>
            {remover}
            <button className="primary" disabled={!text.trim()}>
              Send
            </button>
          </div>
        </form>
      ) : (
        <footer>
          {repliesHere === false && (
            <a className="link-button client-reply" href={mailto(request.email)}>
              <Mail size={16} />
              Reply by email
            </a>
          )}
          {remover}
        </footer>
      )}
    </div>
  );
}
