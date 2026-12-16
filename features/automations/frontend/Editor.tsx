import { useEffect, useRef, useState, type ReactNode } from 'react';
import { CalendarClock, Clock, Send } from 'lucide-react';
import { Delivery, Recipients, available, weekdays } from './Delivery.js';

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
import { clockTime, sendTimes } from './format.js';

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

/**
 * An automation being made from `template` or, with `automation`, changed: whom it goes to,
 * which of the DSP's `phones` sends it and when, how it reads to tomorrow's first people, and where its message is written. `heading`
 * draws the page's heading around its actions. Saved, `onSaved` reads the list again and the
 * page goes back to it (`onDone`); left with changes unsaved, it asks first, and goes on where it
 * was going.
 */
export function Editor({
  template,
  automation,
  overview,
  heading,
  onSaved,
  onDone,
}: {
  template: Template;
  automation?: Automation;
  overview: AutomationsOverview;
  heading: (actions: ReactNode) => ReactNode;
  onSaved: () => void;
  onDone: () => void;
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
      enabled: automation?.enabled ?? true,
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
  const [sendAt, setSendAt] = useState(start.sendAt);
  const [backups, setBackups] = useState(start.backups);
  const [message, setMessage] = useState(start.message);
  const [asking, setAsking] = useState<'test' | 'delete'>();
  const written = message.trim();
  const { data: preview, error } = usePreview(
    useSettled(written, 300),
    backups,
    template.id,
    options.names,
    options.daysOff,
  );
  // One that is off may be saved with no phone yet.
  const saveable =
    Boolean(written) &&
    (!enabled ||
      (available(d, overview) && options.overrides.every((o) => available(o.delivery, overview))));
  // Once saved or discarded, nothing is left to ask about, however the page then moves.
  const released = useRef(false);
  // A move asked for while a save is on its way waits for it, and goes on in place of the list.
  const held = useRef<(() => void) | null>(null);
  const save = useAction(async (then: () => void = onDone) => {
    const input = { enabled, sendAt, backups, phone: d.phone, options, message: written };
    try {
      await (automation ? saveAutomation(automation.id, input) : addAutomation(template.id, input));
    } catch (failure) {
      held.current = null;
      throw failure;
    }
    released.current = true;
    onSaved();
    (held.current ?? then)();
  });
  // Changes leave only through Save or Discard; closing the tab drops them silently.
  const dirty =
    enabled !== start.enabled ||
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
    onSaved();
    onDone();
  });
  const people = preview?.people ?? [];
  const audience = weekly ? 'Scheduled next week' : 'Scheduled tomorrow';

  return (
    <>
      {heading(
        <>
          {automation && (
            <button type="button" className="danger" onClick={() => setAsking('delete')}>
              Delete
            </button>
          )}
          <label className="automations-on">
            On
            <input
              type="checkbox"
              role="switch"
              checked={enabled}
              onChange={(event) => setEnabled(event.target.checked)}
            />
          </label>
          <button type="button" disabled={!written || !mayTest} onClick={() => setAsking('test')}>
            <Send size={16} />
            Send test
          </button>
          <button
            type="button"
            className="primary"
            disabled={save.busy || !saveable}
            onClick={() => void save.run()}
          >
            Save
          </button>
        </>,
      )}
      <div className="automations-editor">
        <div className="automations-panel automations-write">
          <div className="automations-row automations-to">
            <span>To</span>
            <label className="automations-choice">
              <CalendarClock size={16} />
              <select
                aria-label="To"
                value={backups ? 'backups' : 'working'}
                onChange={(event) => setBackups(event.target.value === 'backups')}
              >
                <option value="working">{audience}</option>
                <option value="backups">{audience} + backups</option>
              </select>
            </label>
            {preview?.read && (
              <span className="automations-pill blue">
                {people.length} {people.length === 1 ? 'person' : 'people'}
              </span>
            )}
          </div>
          <div className="automations-row">
            <span>Send</span>
            {weekly ? (
              <label className="automations-choice">
                <select
                  aria-label="Weekday"
                  value={options.weekday}
                  onChange={(e) => setOptions({ ...options, weekday: Number(e.target.value) })}
                >
                  {weekdays.map((day, i) => (
                    <option key={day} value={i}>
                      Every {day}
                    </option>
                  ))}
                </select>
              </label>
            ) : (
              <span className="automations-choice">Every day</span>
            )}
            <span className="automations-at">
              at
              <label className="automations-choice">
                <Clock size={16} />
                <select
                  aria-label="Time"
                  value={sendAt}
                  onChange={(event) => setSendAt(event.target.value)}
                >
                  {sendTimes(start.sendAt).map((time) => (
                    <option key={time} value={time}>
                      {clockTime(time)}
                    </option>
                  ))}
                </select>
              </label>
            </span>
          </div>
          <div className="automations-default">
            <h2>Default delivery</h2>
            <Delivery
              overview={overview}
              value={d}
              onChange={(delivery) => setOptions({ ...options, delivery })}
            />
          </div>
          {weekly && (
            <div className="automations-row">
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
          <MessageBox
            value={message}
            words={template.words}
            disabled={false}
            onChange={setMessage}
          />
        </div>
        {error ? (
          <p className="form-error">Could not load the schedule</p>
        ) : preview ? (
          <Recipients
            preview={preview}
            overview={overview}
            options={options}
            update={setOptions}
            weekly={weekly}
          />
        ) : (
          <p>Loading schedule…</p>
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
    </>
  );
}
