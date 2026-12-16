import { useEffect, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import { Play } from 'lucide-react';
import { messageOf } from '../../../core/shell/frontend/lib/errors.js';
import { Modal } from '../../../core/shell/frontend/ui/index.js';
import { prepareRun, readRunReview, confirmRun } from '../api/client.js';
import type { Automation, RunReview } from '../api/index.js';
import { fullDay, reasons } from './format.js';

type Ready = { ticket: string; review: RunReview };

export function RunNow({
  automation,
  disabled,
  onRun,
}: {
  automation: Automation;
  disabled?: boolean;
  onRun: (id: string) => void;
}) {
  const [open, setOpen] = useState(false);
  const [ready, setReady] = useState<Ready>();
  const [error, setError] = useState('');
  const [busy, setBusy] = useState(false);
  const previous = useRef<Set<string> | null>(null);
  const request = useRef<AbortController | null>(null);
  useEffect(() => () => request.current?.abort(), []);
  const close = () => {
    request.current?.abort();
    previous.current = null;
    setOpen(false);
  };
  async function prepare() {
    request.current?.abort();
    const controller = new AbortController();
    request.current = controller;
    const { signal } = controller;
    setOpen(true);
    setError('');
    setReady(undefined);
    const deadline = Date.now() + 90000;
    try {
      const { ticket } = await prepareRun(automation.id, signal);
      let timer: number | undefined;
      signal.addEventListener('abort', () => window.clearTimeout(timer), { once: true });
      async function read() {
        if (signal.aborted) return;
        try {
          const review = await readRunReview(automation.id, ticket, signal);
          if (signal.aborted) return;
          if (review) setReady({ ticket, review });
          else if (Date.now() >= deadline) setError('Schedule refresh timed out.');
          else timer = window.setTimeout(() => void read(), 1500);
        } catch (e) {
          if (!signal.aborted) setError(messageOf(e));
        }
      }
      await read();
    } catch (e) {
      if (!signal.aborted) setError(messageOf(e));
    }
  }
  async function send(selected: string[]) {
    if (!ready || busy || !selected.length) return;
    previous.current = new Set(selected);
    setBusy(true);
    try {
      await confirmRun(automation.id, ready.ticket, ready.review.revision, selected);
      if (!request.current?.signal.aborted) {
        close();
        onRun(automation.id);
      }
    } catch (e) {
      setError(messageOf(e));
    } finally {
      setBusy(false);
    }
  }
  return (
    <>
      <button type="button" disabled={disabled} onClick={prepare}>
        <Play size={15} />
        Run now
      </button>
      {open &&
        createPortal(
          <Modal title={automation.name} onClose={close} dismissible={!busy}>
            {error ? (
              <>
                <p role="alert" className="form-error">
                  {error}
                </p>
                <div className="form-actions">
                  <button onClick={close}>Close</button>
                  <button onClick={prepare}>Review again</button>
                </div>
              </>
            ) : ready ? (
              <Checklist
                previous={previous.current}
                review={ready.review}
                busy={busy}
                send={send}
                close={close}
              />
            ) : (
              <p role="status" className="muted">
                Refreshing schedule…
              </p>
            )}
          </Modal>,
          document.body,
        )}
    </>
  );
}

function Checklist({
  previous,
  review,
  busy,
  send,
  close,
}: {
  previous: Set<string> | null;
  review: RunReview;
  busy: boolean;
  send: (codes: string[]) => void;
  close: () => void;
}) {
  const eligible = review.people.flatMap((p) =>
    p.code && !p.skipped ? [{ ...p, code: p.code }] : [],
  );
  const skipped = review.people.filter((p) => p.skipped);
  const [selected, setSelected] = useState(
    () => new Set(eligible.filter((p) => !previous || previous.has(p.code)).map((p) => p.code)),
  );
  const [query, setQuery] = useState('');
  const visible = eligible.filter((p) => p.name.toLowerCase().includes(query.trim().toLowerCase()));
  const offline = eligible.filter((p) => p.offline && selected.has(p.code)).length;
  const count = selected.size;
  const all = count === eligible.length;
  return (
    <div className="automations-checklist">
      <strong>
        {fullDay(review.day)}
        {review.end !== review.day && ' – ' + fullDay(review.end)}
      </strong>
      {eligible.length > 0 && (
        <>
          <input
            type="search"
            placeholder="Search employees"
            aria-label="Search employees"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
          />
          <div className="automations-between">
            <b>
              {count} of {eligible.length} selected
            </b>
            <button
              className="text-button"
              disabled={busy}
              onClick={() => setSelected(new Set(all ? [] : eligible.map((p) => p.code)))}
            >
              {all ? 'Clear all' : 'Select all'}
            </button>
          </div>
          <div className="automations-choices">
            {!visible.length && <p className="muted">No matches</p>}
            {visible.map((p) => (
              <div key={p.code}>
                <input
                  type="checkbox"
                  aria-label={p.name}
                  disabled={busy}
                  checked={selected.has(p.code)}
                  onChange={(e) => {
                    const next = new Set(selected);
                    if (e.target.checked) next.add(p.code);
                    else next.delete(p.code);
                    setSelected(next);
                  }}
                />
                <details>
                  <summary>
                    {p.name}
                    <small>
                      {p.channel === 'slack'
                        ? 'Slack DM'
                        : p.channel === 'fallback'
                          ? 'SMS fallback'
                          : 'SMS'}{' '}
                      · {p.destination}
                      {p.offline ? ' · Offline' : ''}
                    </small>
                  </summary>
                  <div className="automations-thread">
                    <b>From {p.sender}</b>
                    <span>{p.body}</span>
                  </div>
                </details>
              </div>
            ))}
          </div>
        </>
      )}
      {!review.people.length && <p className="muted">Nobody scheduled</p>}
      {skipped.length > 0 && (
        <details>
          <summary>Skipped · {skipped.length}</summary>
          {skipped.map((p, i) => (
            <p key={p.code ?? i}>
              {p.name} · {reasons[p.skipped ?? ''] ?? 'Unavailable'}
            </p>
          ))}
        </details>
      )}
      {offline > 0 && (
        <div className="automations-warning">Phone offline · {offline} SMS affected</div>
      )}
      <div className="form-actions">
        <button disabled={busy} onClick={close}>
          Cancel
        </button>
        <button className="primary" disabled={!count || busy} onClick={() => send([...selected])}>
          {busy ? 'Sending…' : 'Send to ' + count + (count === 1 ? ' employee' : ' employees')}
        </button>
      </div>
    </div>
  );
}
