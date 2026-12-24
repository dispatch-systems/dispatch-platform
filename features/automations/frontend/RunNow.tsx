import { useEffect, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import { Play } from 'lucide-react';
import { messageOf } from '../../../core/shell/frontend/lib/errors.js';
import { useAction } from '../../../core/shell/frontend/runtime/useAction.js';
import { Modal } from '../../../core/shell/frontend/ui/index.js';
import { prepareRun, readRunReview, confirmRun } from '../api/client.js';
import type { Automation, RunReview } from '../api/index.js';
import { Roster } from './Roster.js';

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
  const [readError, setReadError] = useState('');
  const previous = useRef<Set<string> | null>(null);
  const request = useRef<AbortController | null>(null);
  useEffect(() => () => request.current?.abort(), []);
  const close = () => {
    request.current?.abort();
    previous.current = null;
    setOpen(false);
  };
  const confirm = useAction(
    async (selected: string[]) => {
      if (!ready || !selected.length) return;
      previous.current = new Set(selected);
      await confirmRun(automation.id, ready.ticket, ready.review.revision, selected);
      if (!request.current?.signal.aborted) {
        close();
        onRun(automation.id);
      }
    },
    { inline: true },
  );
  /** Reads who a run would reach now, under a new ticket or `existingTicket`. */
  const prepare = useAction(
    async (existingTicket?: string) => {
      request.current?.abort();
      const controller = new AbortController();
      request.current = controller;
      const { signal } = controller;
      setOpen(true);
      setReadError('');
      confirm.clear();
      setReady(undefined);
      const deadline = Date.now() + 90000;
      try {
        const ticket = existingTicket ?? (await prepareRun(automation.id, signal)).ticket;
        let timer: number | undefined;
        signal.addEventListener('abort', () => window.clearTimeout(timer), { once: true });
        async function read() {
          if (signal.aborted) return;
          try {
            const review = await readRunReview(automation.id, ticket, signal);
            if (signal.aborted) return;
            if (review) setReady({ ticket, review });
            else if (Date.now() >= deadline) setReadError('Schedule refresh timed out.');
            else timer = window.setTimeout(() => void read(), 1500);
          } catch (e) {
            if (!signal.aborted) setReadError(messageOf(e));
          }
        }
        await read();
      } catch (e) {
        if (!signal.aborted) throw e;
      }
    },
    { inline: true },
  );
  const { busy } = confirm;
  const error = readError || prepare.error || confirm.error;
  return (
    <>
      <button type="button" disabled={disabled} onClick={() => void prepare.run()}>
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
                  <button onClick={() => void prepare.run()}>Review again</button>
                </div>
              </>
            ) : ready ? (
              <Checklist
                previous={previous.current}
                review={ready.review}
                refresh={(selected) => {
                  previous.current = new Set(selected);
                  void prepare.run(ready.ticket);
                }}
                busy={busy}
                send={(selected) => {
                  if (!busy) void confirm.run(selected);
                }}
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
  refresh,
  close,
}: {
  previous: Set<string> | null;
  review: RunReview;
  busy: boolean;
  send: (codes: string[]) => void;
  refresh: (selected: Set<string>) => void;
  close: () => void;
}) {
  const eligible = review.people.flatMap((p) =>
    p.code && !p.skipped ? [{ ...p, code: p.code }] : [],
  );
  const [selected, setSelected] = useState(
    () => new Set(eligible.filter((p) => !previous || previous.has(p.code)).map((p) => p.code)),
  );
  const offline = eligible.filter((p) => p.offline && selected.has(p.code)).length;
  const count = selected.size;
  return (
    <div className="automations-checklist">
      {!!review.people.length && (
        <Roster
          people={review.people}
          day={review.day}
          end={review.end}
          selection={{ codes: selected, change: setSelected, busy }}
        />
      )}
      {!review.people.length && <p className="muted">Nobody scheduled</p>}
      {offline > 0 && (
        <div className="automations-warning">Phone offline · {offline} SMS affected</div>
      )}
      <div className="form-actions">
        {review.people.some(
          (p) => p.skipped === 'offboarded_number' || p.skipped === 'shared_number',
        ) && (
          <button disabled={busy} onClick={() => refresh(selected)}>
            Refresh recipients
          </button>
        )}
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
