import { useEffect, useState } from 'react';
import { Mail, MessageSquare, Send, Slack, RefreshCw } from 'lucide-react';
import { DataState, ErrorBox, Modal } from '../../../../core/shell/frontend/ui/index.js';
import { randomId } from '../../../../core/shell/frontend/lib/random-id.js';
import { useAction } from '../../../../core/shell/frontend/runtime/useAction.js';
import { useData } from '../../../../core/shell/frontend/runtime/data-reads.js';
import { writeupUrl } from '../../api/client.js';
import type { ConductWriteup } from '../../api/index.js';
import { send, type Channel, type Delivery, type Operation } from '../../api/electronic.js';
import { PdfActions } from './PdfActions.js';
import './delivery.css';

const channels = [
  ['Text message', MessageSquare],
  ['Email', Mail],
  ['Slack', Slack],
] as const;
const titles = {
  send: 'Send electronically',
  resend: 'Resend',
  replace: 'Replace link and PIN',
  revoke: 'Revoke link',
  paper: 'Switch to paper',
};

type Props = {
  writeup: ConductWriteup;
  sendOnOpen?: number;
  opened: () => void;
  refresh: () => void;
};
export function DeliveryPanel({ writeup: w, sendOnOpen, opened, refresh }: Props) {
  const read = useData<Delivery>(`${writeupUrl(w.id)}/electronic`, 0);
  const [operation, setOperation] = useState<Operation | undefined>(
    sendOnOpen === w.revision ? 'send' : undefined,
  );
  useEffect(() => {
    if (sendOnOpen !== undefined) opened();
  }, [opened, sendOnOpen]);
  const info = read.data;
  const paper = !!w.signedOn && !w.electronic;
  const pending = info?.active;
  const target = info?.choices.find((d) => d.id === pending?.destination);
  const reload = () => {
    read.refresh();
    refresh();
  };
  if (info && info.revision !== w.revision)
    return (
      <button type="button" onClick={reload}>
        Refresh writeup
      </button>
    );
  if (paper && !info?.events.length) return null;
  return (
    <section className="conduct-delivery">
      <div className="conduct-delivery-actions">
        {w.electronic && <PdfActions id={w.id} />}
        {!paper &&
          (pending ? (
            <>
              <strong>
                {w.electronic ? 'Copy requested' : pending.viewed ? 'Viewed' : 'Awaiting signature'}
              </strong>
              <span>
                {pending.channel} {target?.label}
              </span>
              {target && (
                <button type="button" onClick={() => setOperation('resend')}>
                  Resend
                </button>
              )}
              <button type="button" onClick={() => setOperation('replace')}>
                Replace link and PIN
              </button>
              {!w.electronic && (
                <button type="button" onClick={() => setOperation('paper')}>
                  Switch to paper
                </button>
              )}
              <button type="button" className="danger" onClick={() => setOperation('revoke')}>
                Revoke link
              </button>
            </>
          ) : (
            <button type="button" onClick={() => setOperation('send')}>
              <Send size={16} />
              {w.electronic ? 'Send copy' : 'Send'}
            </button>
          ))}
        {!!info?.events.length && (
          <button type="button" aria-label="Refresh activity" onClick={reload}>
            <RefreshCw size={15} />
          </button>
        )}
      </div>
      <ErrorBox message={read.error} />
      {!!info?.events.length && (
        <details className="conduct-activity" open>
          <summary>Activity</summary>
          <ol>
            {info.events.map((event) => (
              <li key={event.seq}>
                <div>
                  <strong>{event.action}</strong>
                  {event.status && (
                    <span className={event.status === 'Failed' ? 'conduct-state-refused' : ''}>
                      {' '}
                      · {event.status}
                    </span>
                  )}
                  <div className="muted">
                    {[event.actor, event.channel, event.sender, event.recipient]
                      .filter(Boolean)
                      .join(' · ')}
                  </div>
                  {event.comments && <p>{event.comments}</p>}
                </div>
                <time dateTime={event.at}>
                  {new Date(event.at).toLocaleString(undefined, {
                    dateStyle: 'medium',
                    timeStyle: 'short',
                  })}
                </time>
              </li>
            ))}
          </ol>
        </details>
      )}
      {operation && (
        <DataState data={info} error={read.error} retry={read.refresh}>
          {(data) => (
            <SendDialog
              data={data}
              w={w}
              action={data.active && operation === 'send' ? 'resend' : operation}
              close={() => setOperation(undefined)}
              saved={() => {
                setOperation(undefined);
                reload();
              }}
            />
          )}
        </DataState>
      )}
    </section>
  );
}

function SendDialog({
  w,
  data,
  action,
  close,
  saved,
}: {
  w: ConductWriteup;
  data: Delivery;
  action: Operation;
  close: () => void;
  saved: () => void;
}) {
  const [request] = useState(randomId);
  const sending = action !== 'paper' && action !== 'revoke';
  const existing = data.choices.find((d) => d.id === data.active?.destination);
  const initial = existing ?? data.choices[0];
  const [channel, setChannel] = useState<Channel>(initial?.channel ?? 'Text message');
  const [choice, setChoice] = useState(initial?.id);
  const available = data.choices.filter((d) => d.channel === channel);
  const selected = action === 'resend' ? existing : available.find((d) => d.id === choice);
  const phones = [...new Set(available.map((d) => d.sender))];
  const title = action === 'send' && w.electronic ? 'Send copy' : titles[action];
  const submit = useAction(
    async () => {
      await send(w.id, {
        revision: w.revision,
        version: data.version,
        action,
        destination: sending ? (selected?.id ?? '') : '',
        request,
      });
      saved();
    },
    { inline: true, success: sending ? 'Message queued' : 'Link closed' },
  );
  return (
    <Modal title={title} dismissible={!submit.busy} onClose={close}>
      <div className="conduct-send">
        <strong>{w.personName}</strong>
        {sending && action !== 'resend' && (
          <div className="conduct-channels">
            {channels.map(([name, Icon]) => {
              const first = data.choices.find((d) => d.channel === name);
              return (
                <button
                  type="button"
                  key={name}
                  aria-pressed={channel === name}
                  disabled={!first || submit.busy}
                  onClick={() => {
                    setChannel(name);
                    setChoice(first?.id);
                    submit.clear();
                  }}
                >
                  <Icon size={17} />
                  {name}
                </button>
              );
            })}
          </div>
        )}
        {sending && selected && (
          <>
            {selected.sender && (
              <label>
                From
                <select
                  value={selected.sender}
                  disabled={action === 'resend' || submit.busy}
                  onChange={(e) =>
                    setChoice(
                      available.find(
                        (d) => d.sender === e.target.value && d.label === selected.label,
                      )?.id,
                    )
                  }
                >
                  {phones.map((name) => (
                    <option key={name}>{name}</option>
                  ))}
                </select>
              </label>
            )}
            <label>
              {action === 'resend' ? selected.channel : 'To'}
              <select
                value={selected.id}
                disabled={action === 'resend' || submit.busy}
                onChange={(e) => setChoice(e.target.value)}
              >
                {available
                  .filter((d) => d.sender === selected.sender)
                  .map((d) => (
                    <option key={d.id} value={d.id}>
                      {d.label}
                    </option>
                  ))}
              </select>
            </label>
          </>
        )}
        {sending && !selected && <ErrorBox message="No available delivery method." />}
        <ErrorBox message={submit.error} />
        <div className="form-actions">
          <button type="button" onClick={close} disabled={submit.busy}>
            Cancel
          </button>
          <button
            type="button"
            className={sending ? 'primary' : 'danger'}
            disabled={submit.busy || (sending && !selected)}
            onClick={() => void submit.run()}
          >
            {action === 'send' ? (w.electronic ? 'Send copy' : 'Send link and PIN') : title}
          </button>
        </div>
      </div>
    </Modal>
  );
}
