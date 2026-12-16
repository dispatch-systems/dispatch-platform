import { useEffect, useRef, useState, type ReactNode } from 'react';
import { RunNow } from './RunNow.js';
import { Send } from 'lucide-react';
import { Progress, Schedule, Summary, steps, type Page } from './Setup.js';
import { Drivers, Issues, Review, ScheduleState, recipients } from './Review.js';
import { Delivery, available } from './Delivery.js';

import { useAction } from '../../../core/shell/frontend/runtime/useAction.js';
import { useLeaveGuard, type Leave } from '../../../core/shell/frontend/runtime/leave.js';
import { useSettled } from '../../../core/shell/frontend/runtime/useSettled.js';
import { ConfirmDialog, Modal, SaveChangesDialog } from '../../../core/shell/frontend/ui/index.js';
import {
  addAutomation,
  deleteAutomation,
  saveAutomation,
  sendTest,
  usePreview,
} from '../api/client.js';
import type {
  Automation,
  AutomationsOverview,
  Options,
  Workspace,
  Template,
} from '../api/index.js';
import { MessageBox } from './MessageBox.js';

/** Asks for the number a test goes to, and sends it. */
function TestDialog({
  send,
  workspace,
  onClose,
}: {
  workspace: Workspace | undefined;
  send: (to: string) => Promise<unknown>;
  onClose: () => void;
}) {
  const [to, setTo] = useState('');
  const { run, busy, error } = useAction(send, { success: 'Test queued', inline: true });
  return (
    <Modal title="Send test" onClose={onClose}>
      <form
        onSubmit={async (event) => {
          event.preventDefault();
          if (await run(to)) onClose();
        }}
      >
        {workspace ? (
          <label>
            Slack recipient
            <select required value={to} onChange={(e) => setTo(e.target.value)}>
              <option value="">Choose a member</option>
              {workspace.members.map((m) => (
                <option key={m.id} value={m.id}>
                  {m.label} · {m.id}
                </option>
              ))}
            </select>
          </label>
        ) : (
          <label>
            Phone number
            <input type="tel" value={to} onChange={(event) => setTo(event.target.value)} required />
          </label>
        )}
        {error && <p className="form-error">{error}</p>}
        <div className="form-actions">
          <button type="button" onClick={onClose}>
            Cancel
          </button>
          <button className="primary" disabled={busy || !to.trim()}>
            Send
          </button>
        </div>
      </form>
    </Modal>
  );
}

/** Creation and quick edits share a draft. Moving between sections never saves it. */
export function Editor({
  template,
  automation,
  overview,
  heading,
  refreshOverview,
  onDone,
  onRun,
}: {
  template: Template;
  automation?: Automation;
  overview: AutomationsOverview;
  heading: (actions: ReactNode) => ReactNode;
  refreshOverview: () => void;
  onDone: () => void;
  onRun: (id: string) => void;
}) {
  const { phones, workspaces } = overview;
  const weekly = template.id === 'weekly_schedule';
  const [start] = useState(() => {
    const phone = automation?.phone ?? (phones.length === 1 ? phones[0]?.id : '') ?? '';
    const saved = automation?.options;
    const options: Options = {
      weekday: saved?.weekday ?? 5,
      names: saved?.names ?? false,
      daysOff: saved?.daysOff ?? false,
      overrides: saved?.overrides ?? [],
      delivery: {
        method: saved?.delivery.method ?? (phones.length ? 'sms' : 'slack'),
        team: saved?.delivery.team || (workspaces.length === 1 ? workspaces[0]?.id : '') || '',
        sender: saved?.delivery.sender || 'Scheduling',
        phone,
        number: '',
        account: '',
      },
    };
    return {
      options,
      enabled: automation?.enabled ?? false,
      sendAt: automation?.sendAt ?? template.sendAt,
      backups: automation?.backups ?? false,
      message: automation?.message ?? template.message,
    };
  });
  const [options, setOptions] = useState(start.options);
  const d = options.delivery;
  const workspace = d.method === 'sms' ? undefined : workspaces.find((t) => t.id === d.team);
  const chosen = phones.find((p) => p.id === d.phone);
  const mayTest =
    d.method === 'sms' ? chosen?.mayText : workspace && overview.mayChat && d.sender.trim();
  const [enabled, setEnabled] = useState(start.enabled);
  const [time, setTime] = useState(start.sendAt || template.sendAt);
  const [manual, setManual] = useState(!start.sendAt);
  const sendAt = manual ? '' : time;
  const [backups, setBackups] = useState(start.backups);
  const [message, setMessage] = useState(start.message);
  const [asking, setAsking] = useState<'test' | 'delete'>();
  const written = message.trim();
  const settled = useSettled(written, 300);
  const { data, error, refresh } = usePreview(
    settled,
    backups,
    template.id,
    options.names,
    options.daysOff,
  );
  const preview = !error && settled === written ? data : undefined;
  // One that is off may be saved with no phone yet.
  const invalid =
    !available(d, overview) || options.overrides.some((o) => !available(o.delivery, overview));
  const value = {
    enabled: !manual && enabled,
    sendAt,
    backups,
    phone: d.phone,
    options,
    message: written,
  };
  const saveable = Boolean(written) && (!(enabled || manual) || !invalid);
  // Once saved or discarded, nothing is left to ask about, however the page then moves.
  const released = useRef(false);
  // A move asked for while a save is on its way waits for it, and goes on in place of the list.
  const held = useRef<(() => void) | null>(null);
  const save = useAction(async (then: () => void = onDone) => {
    try {
      await (automation ? saveAutomation(automation.id, value) : addAutomation(template.id, value));
    } catch (failure) {
      held.current = null;
      throw failure;
    }
    released.current = true;
    refreshOverview();
    (held.current ?? then)();
  });
  // Changes leave only through Save or Discard; closing the tab drops them silently.
  const dirty =
    value.enabled !== start.enabled ||
    sendAt !== start.sendAt ||
    backups !== start.backups ||
    JSON.stringify(options) !== JSON.stringify(start.options) ||
    message !== start.message;
  const [leaving, setLeaving] = useState<(() => void) | null>(null);
  const guard = useRef<Leave | null>(null);
  useEffect(() => {
    guard.current = (then) => {
      if (released.current) then();
      else if (save.busy) held.current = then;
      else if (dirty) setLeaving(() => then);
      else then();
    };
  });
  useLeaveGuard(guard);
  const remove = useAction(async () => {
    if (automation) await deleteAutomation(automation.id);
    released.current = true;
    refreshOverview();
    onDone();
  });
  const [page, setPage] = useState<Page>(automation ? 'Summary' : 'Schedule');
  const [returnTo, setReturnTo] = useState<Page>('Summary');
  const root = useRef<HTMLDivElement>(null);
  const go = (next: Page) => {
    if (next === 'Drivers') setReturnTo(page);
    // A phone may have gone offline since setup started.
    if (next === 'Review') {
      refreshOverview();
      refresh();
    }
    setPage(next);
    root.current?.focus();
  };
  const rows = recipients(preview?.people ?? [], options, overview);
  const drivers = () => go('Drivers');
  const loaded = <ScheduleState preview={preview} error={error} retry={refresh} />;
  const index = steps.findIndex((s) => s === page);
  const next = steps[index + 1];
  function advance() {
    if (page === 'Drivers') go(returnTo);
    else if (page === 'Summary') go('Review');
    else if (automation) go('Summary');
    else if (next) go(next);
  }
  const previous = steps[index - 1];
  const review = page === 'Review';
  const summary = page === 'Summary';
  const editing = !!automation && !summary && !review && page !== 'Drivers';

  return (
    <div className="automations-editor" ref={root} tabIndex={-1}>
      {heading(
        <>
          <span className={'automations-pill' + (value.enabled ? ' blue' : '')}>
            {manual ? 'Manual only' : enabled ? 'On' : 'Off'}
          </span>
          {automation && summary && (
            <RunNow automation={automation} disabled={dirty} onRun={onRun} />
          )}
        </>,
      )}
      {!automation && page !== 'Drivers' && <Progress step={page} go={go} />}
      <div className="automations-stage">
        {(editing || page === 'Drivers') && <h2>{page}</h2>}
        {summary && (
          <>
            <Summary value={value} overview={overview} weekly={weekly} preview={preview} go={go} />
            {loaded}
            {preview && !preview.incomplete && <Issues rows={rows} show={drivers} />}
          </>
        )}
        {page === 'Schedule' && (
          <>
            <Schedule
              value={value}
              weekly={weekly}
              initial={time}
              count={preview?.read ? rows.length : undefined}
              setTime={(next) => {
                setManual(!next);
                if (next) setTime(next);
              }}
              setBackups={setBackups}
              setDay={(weekday) => setOptions({ ...options, weekday })}
            />
            {loaded}
          </>
        )}
        {page === 'Delivery' && (
          <Delivery
            overview={overview}
            value={d}
            onChange={(delivery) => setOptions({ ...options, delivery })}
          />
        )}
        {page === 'Message' && (
          <>
            <MessageBox
              value={message}
              words={template.words}
              disabled={false}
              onChange={setMessage}
            />
            {weekly && (
              <div className="automations-format">
                <label className="automations-check">
                  <input
                    type="checkbox"
                    checked={options.names}
                    onChange={(e) => setOptions({ ...options, names: e.target.checked })}
                  />
                  Shift names
                </label>
                <label className="automations-check">
                  <input
                    type="checkbox"
                    checked={options.daysOff}
                    onChange={(e) => setOptions({ ...options, daysOff: e.target.checked })}
                  />
                  Days off
                </label>
              </div>
            )}
            <details>
              <summary>Preview message</summary>
              {loaded}
              {preview && <Review rows={rows} preview={preview} options={options} />}
            </details>
          </>
        )}
        {page === 'Drivers' && (
          <>
            {loaded}
            {preview && (
              <Drivers
                rows={rows}
                overview={overview}
                options={options}
                update={setOptions}
                weekly={weekly}
              />
            )}
          </>
        )}
        {review && (
          <>
            {loaded}
            {preview && <Review rows={rows} preview={preview} options={options} show={drivers} />}
            {!written && (
              <button className="text-button" onClick={() => go('Message')}>
                Write a message
              </button>
            )}
            {(enabled || manual) && invalid && (
              <button
                className="text-button"
                onClick={() => go(available(d, overview) ? 'Drivers' : 'Delivery')}
              >
                Choose a sender
              </button>
            )}
            <div className="automations-between">
              {!manual && (
                <label className="automations-on">
                  <input
                    type="checkbox"
                    role="switch"
                    checked={enabled}
                    onChange={(event) => setEnabled(event.target.checked)}
                  />
                  Enable automation
                </label>
              )}
              <button disabled={!written || !mayTest} onClick={() => setAsking('test')}>
                <Send size={16} />
                Send test
              </button>
            </div>
          </>
        )}
      </div>
      <div className="automations-footer">
        {summary && (
          <button className="danger" onClick={() => setAsking('delete')}>
            Delete
          </button>
        )}
        {review && automation ? (
          <button onClick={() => go('Summary')}>Back to setup</button>
        ) : (
          !automation && previous && <button onClick={() => go(previous)}>Previous</button>
        )}
        {review ? (
          <button
            className="primary"
            disabled={save.busy || !saveable || !preview || !!error}
            onClick={() => void save.run()}
          >
            {automation ? 'Save changes' : 'Save automation'}
          </button>
        ) : (
          <button className="primary" onClick={advance}>
            {summary
              ? 'Review'
              : editing || page === 'Drivers'
                ? 'Done'
                : 'Continue to ' + next?.toLowerCase()}
          </button>
        )}
      </div>
      {asking === 'test' && (
        <TestDialog
          workspace={workspace}
          send={(to) =>
            sendTest(
              template.id,
              written,
              d.phone,
              to,
              workspace ? { team: workspace.id, sender: d.sender } : undefined,
            )
          }
          onClose={() => setAsking(undefined)}
        />
      )}
      {leaving && (
        <SaveChangesDialog
          saveable={saveable && !save.busy}
          discard={() => {
            released.current = true;
            setLeaving(null);
            leaving();
          }}
          save={() => save.run(leaving)}
          stay={() => setLeaving(null)}
        >
          This automation has unsaved changes.
        </SaveChangesDialog>
      )}
      {asking === 'delete' && automation && (
        <ConfirmDialog
          title={`Delete ${automation.name}?`}
          confirm="Delete"
          tone="danger"
          busy={remove.busy}
          onConfirm={() => void remove.run()}
          onCancel={() => setAsking(undefined)}
        >
          It stops sending, and its history goes with it.
        </ConfirmDialog>
      )}
    </div>
  );
}
