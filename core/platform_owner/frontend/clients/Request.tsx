import { useEffect, useRef, useState, useSyncExternalStore } from 'react';
import { Mail, Paperclip, Trash2 } from 'lucide-react';
import type { DemoRequest, DemoStatus } from '../../api/index.js';
import { readDemoRequest, replyToDemoRequest, useDemoConversation } from '../../api/client.js';
import { deviceTimezone, time } from '../../../shell/frontend/lib/format.js';
import { keepUnsaved } from '../../../shell/frontend/runtime/browser-update.js';
import { useAction } from '../../../shell/frontend/runtime/useAction.js';
import { DataState, DspAvatar } from '../../../shell/frontend/ui/index.js';
import { statusLabels, statuses } from './statuses.js';

// A link that writes to `email`. The address is a visitor's own text, and a valid one may hold
// `?` or `#`: encoded, nothing in it ends the address to add a subject or someone to copy.
const mailto = (email: string) => `mailto:${encodeURIComponent(email)}`;

// What the owner has written to each request and not sent, for as long as the page is open:
// looking at another request loses none of it. Whichever request is open shows its own as it
// changes, also when that is a reply that failed after the owner had looked away and back.
const drafts = new Map<string, string>();
const shownDrafts = new Set<() => void>();
// They outlive this page, so the hold that keeps a reload from losing them does too.
let release: (() => void) | undefined;
const watchDrafts = (changed: () => void) => {
  shownDrafts.add(changed);
  return () => void shownDrafts.delete(changed);
};
function draft(id: string, written: string) {
  if (written) drafts.set(id, written);
  else drafts.delete(id);
  if (drafts.size) release ??= keepUnsaved();
  else {
    release?.();
    release = undefined;
  }
  for (const changed of shownDrafts) changed();
}
/** Drops what was written to each request that is `gone`. */
export function forgetDrafts(gone: (id: string) => boolean) {
  for (const id of drafts.keys()) if (gone(id)) draft(id, '');
}
/** Puts back a reply that wasn't sent, ahead of whatever the owner has written since. */
function putBack(id: string, written: string) {
  const since = drafts.get(id);
  draft(id, since ? `${written}\n\n${since}` : written);
}
// Whether the owner replies from the page, as the last conversation read said: the next request
// opens with the right foot at once.
const last: { replies?: boolean } = {};
/** How often an open conversation looks for more, in ms: sooner while a reply is being sent. */
const SETTLED = 10_000;
const SENDING = 2_000;
/** The longest reply the box takes, in UTF-16 units as the server counts it (`REPLY_MOST`). */
const MOST = 5000;
/** The start of a message as the list of requests shows it: on one line, 140 characters. */
const start = (body: string) =>
  [...body.split(/\s+/).filter(Boolean).join(' ')].slice(0, 140).join('');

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
  heard,
}: {
  request: DemoRequest;
  titled?: boolean;
  setStatus: (request: DemoRequest, status: DemoStatus) => void;
  /** Asks to delete it; the page confirms first. */
  remove: (request: DemoRequest) => void;
  /** Says the conversation holds more than the list of requests has heard of. */
  heard: () => void;
}) {
  const zone = deviceTimezone();
  const [hurried, hurry] = useState(false);
  const { data, error, refresh } = useDemoConversation(
    request.id,
    hurried ? SENDING : SETTLED,
    request.latest?.text,
  );
  const messages = data?.messages ?? [];
  const beingSent = messages.some((message) => message.delivery === 'sending');
  useEffect(() => hurry(beingSent), [beingSent]);
  // Until this conversation is read, the foot is as the last one's was; one that can't be read
  // is not replied to.
  const repliesHere = data ? data.replies : error ? undefined : last.replies;
  useEffect(() => {
    if (data) last.replies = data.replies;
  }, [data]);
  // An answer is read once the page shows it: the last one this conversation holds. Each is
  // said to be read once the server has heard it. Where the server holds a newer one, the
  // request stays unread until this conversation, read again, shows that one. Where saying so
  // failed, it is said again when the requests are next read and the request is still unread.
  const answer = messages.filter((message) => !message.mine).at(-1)?.id;
  const said = useRef<string>(undefined);
  useEffect(() => {
    if (!request.unread || !answer || said.current === answer) return;
    said.current = answer;
    void readDemoRequest(request.id, answer).catch(() => {
      if (said.current === answer) said.current = undefined;
    });
  }, [request.id, request.unread, answer]);
  // When this conversation reads an answer before the list of requests has, the list is read
  // again: its row, its place and the count show the answer at once.
  const newest = messages.at(-1);
  const read = newest && `${newest.mine}:${start(newest.body)}`;
  const listed = request.latest && `${request.latest.mine}:${request.latest.text}`;
  useEffect(() => {
    if (read !== undefined && read !== listed) heard();
  }, [read, listed, heard]);

  const text = useSyncExternalStore(watchDrafts, () => drafts.get(request.id) ?? '');
  // A reply on its way to the server, shown as written until the conversation holds it: the
  // owner's own that it didn't hold when the reply left, which a read of the conversation may
  // bring before the server has answered the reply. It is never shown twice.
  const [left, setLeft] = useState<{ written: string; held: Set<string> }>();
  const leaving =
    left && !messages.some((message) => message.mine && !left.held.has(message.id))
      ? left.written
      : undefined;
  const reply = useAction(async (written: string) => {
    setLeft({ written, held: new Set(messages.map((message) => message.id)) });
    draft(request.id, '');
    try {
      await replyToDemoRequest(request.id, written);
    } catch (failed) {
      // Not sent: it is back in the box, to send again.
      putBack(request.id, written);
      throw failed;
    } finally {
      setLeft(undefined);
    }
  });
  const box = useRef<HTMLTextAreaElement>(null);
  const send = () => {
    const written = text.trim();
    if (!written || reply.busy) return;
    void reply.run(written);
    // The box stays where the next thing is written.
    box.current?.focus();
  };
  // A reply that wasn't sent goes back in the box, to change or send again.
  const again = (written: string) => {
    putBack(request.id, written);
    box.current?.focus();
  };
  // The newest message is the one in view: at once as the request opens, and gliding there as
  // more is written.
  const body = useRef<HTMLDivElement>(null);
  const shown = useRef(false);
  const count = messages.length + (leaving ? 1 : 0);
  useEffect(() => {
    const view = body.current;
    if (!view) return;
    const glide = shown.current && !matchMedia('(prefers-reduced-motion: reduce)').matches;
    view.scrollTo({ top: view.scrollHeight, behavior: glide ? 'smooth' : 'auto' });
    if (data) shown.current = true;
  }, [count, data]);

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
        <DataState data={data} error={error} retry={refresh}>
          {() =>
            messages.map((message) => (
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
                  {message.delivery === 'failed' && (
                    <>
                      <small className="client-failed">Not sent</small>
                      {repliesHere && (
                        <button type="button" onClick={() => again(message.body)}>
                          Try again
                        </button>
                      )}
                    </>
                  )}
                </header>
                {message.body && <p>{message.body}</p>}
                {message.attachments > 0 && (
                  <small className="client-files">
                    <Paperclip size={13} />
                    {message.attachments === 1
                      ? '1 attachment, not kept'
                      : `${message.attachments} attachments, not kept`}
                  </small>
                )}
              </article>
            ))
          }
        </DataState>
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
            ref={box}
            aria-label={`Reply to ${first}`}
            placeholder={`Reply to ${first}`}
            rows={3}
            maxLength={MOST}
            value={text}
            onChange={(event) => draft(request.id, event.target.value)}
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
