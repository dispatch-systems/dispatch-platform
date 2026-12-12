import { useEffect, useRef, useState, type ReactNode } from 'react';
import { CalendarClock, Clock, Repeat, Send, Smartphone } from 'lucide-react';
import { PersonAvatar } from '../../../core/shell/frontend/runtime/PersonAvatar.js';
import { useAction } from '../../../core/shell/frontend/runtime/useAction.js';
import { useLeaveGuard, type Leave } from '../../../core/shell/frontend/runtime/leave.js';
import {
  ConfirmDialog,
  Empty,
  Modal,
  SaveChangesDialog,
} from '../../../core/shell/frontend/ui/index.js';
import {
  addAutomation,
  deleteAutomation,
  saveAutomation,
  sendTest,
  usePreview,
} from '../api/client.js';
import type { Automation, Phone, Preview, Template } from '../api/index.js';
import { audience } from './AutomationList.js';
import { MessageBox } from './MessageBox.js';
import { clockTime, fullDay, phoneNumber, sendTimes } from './format.js';

/** How many of tomorrow's people are listed before Show all, and how many texts are shown. */
const LISTED = 12;
const SHOWN = 3;

/** `value`, once it has stood for `wait` milliseconds. */
function useSettled<T>(value: T, wait: number) {
  const [settled, setSettled] = useState(value);
  useEffect(() => {
    const timer = setTimeout(() => setSettled(value), wait);
    return () => clearTimeout(timer);
  }, [value, wait]);
  return settled;
}

/** Tomorrow's people, each with when they start, or that there's no number to text them at. */
function Tomorrow({ preview }: { preview: Preview }) {
  const [all, setAll] = useState(false);
  const { people } = preview;
  return (
    <aside className="automations-panel automations-tomorrow">
      <div className="automations-tomorrow-head">
        <h2>Tomorrow</h2>
        {preview.read && <span className="automations-pill blue">{people.length} people</span>}
        <span>{fullDay(preview.day)}</span>
      </div>
      {!preview.read && <Empty title="No schedule for tomorrow yet" />}
      <ul>
        {(all ? people : people.slice(0, LISTED)).map((person, index) => (
          <li key={index}>
            <PersonAvatar
              name={person.name}
              code={person.code}
              photo={person.photo}
              className="automations-face"
            />
            <b>{person.name}</b>
            {person.hasNumber ? (
              <span>{person.start}</span>
            ) : (
              <span className="automations-pill bad">No phone number</span>
            )}
          </li>
        ))}
      </ul>
      {!all && people.length > LISTED && (
        <button type="button" className="text-button" onClick={() => setAll(true)}>
          Show all {people.length}
        </button>
      )}
    </aside>
  );
}

/** Asks for the number a test goes to, and sends it. */
function TestDialog({
  send,
  onClose,
}: {
  send: (to: string) => Promise<unknown>;
  onClose: () => void;
}) {
  const [to, setTo] = useState('');
  const { run, busy, error } = useAction(send, { success: 'Test sent', inline: true });
  return (
    <Modal title="Send test" onClose={onClose}>
      <form
        onSubmit={async (event) => {
          event.preventDefault();
          if (await run(to)) onClose();
        }}
      >
        <label>
          Phone number
          <input type="tel" value={to} onChange={(event) => setTo(event.target.value)} required />
        </label>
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
  phones,
  heading,
  onSaved,
  onDone,
}: {
  template: Template;
  automation?: Automation;
  phones: readonly Phone[];
  heading: (actions: ReactNode) => ReactNode;
  onSaved: () => void;
  onDone: () => void;
}) {
  // One made new starts from the first phone; one whose phone was removed has none until picked.
  const [start] = useState(() => ({
    enabled: automation?.enabled ?? true,
    sendAt: automation?.sendAt ?? template.sendAt,
    backups: automation?.backups ?? false,
    phone: automation?.phone ?? phones[0]?.id ?? '',
    message: automation?.message ?? template.message,
  }));
  const [enabled, setEnabled] = useState(start.enabled);
  const [sendAt, setSendAt] = useState(start.sendAt);
  const [backups, setBackups] = useState(start.backups);
  const [phone, setPhone] = useState(start.phone);
  const chosen = phones.find((each) => each.id === phone);
  const from = chosen?.id ?? '';
  const [message, setMessage] = useState(start.message);
  const [asking, setAsking] = useState<'test' | 'delete'>();
  const written = message.trim();
  const { data: preview } = usePreview(useSettled(written, 300), backups);
  // One that is off may be saved with no phone yet.
  const saveable = Boolean(written) && (!enabled || Boolean(from));
  // Once saved or discarded, nothing is left to ask about, however the page then moves.
  const released = useRef(false);
  // A move asked for while a save is on its way waits for it, and goes on in place of the list.
  const held = useRef<(() => void) | null>(null);
  const save = useAction(async (then: () => void = onDone) => {
    const input = { enabled, sendAt, backups, phone: from, message: written };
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
    phone !== start.phone ||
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
  const example = people.length === 0 && preview?.example;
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
          <button
            type="button"
            disabled={!written || !chosen?.mayText}
            onClick={() => setAsking('test')}
          >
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
          <div className="automations-row">
            <span>To</span>
            <label className="automations-choice">
              <CalendarClock size={16} />
              <select
                aria-label="To"
                value={backups ? 'backups' : 'working'}
                onChange={(event) => setBackups(event.target.value === 'backups')}
              >
                <option value="working">{audience(false)}</option>
                <option value="backups">{audience(true)}</option>
              </select>
            </label>
            {preview?.read && (
              <span className="automations-pill blue">{preview.people.length} people</span>
            )}
          </div>
          <div className="automations-row">
            <span>From</span>
            <label className="automations-choice">
              <Smartphone size={16} />
              <select
                aria-label="From"
                value={from}
                required
                onChange={(event) => setPhone(event.target.value)}
              >
                {!from && <option value="">Choose a phone</option>}
                {phones.map((each) => (
                  <option key={each.id} value={each.id}>
                    {each.name} · {phoneNumber(each.number)}
                    {each.online ? '' : ' · Offline'}
                  </option>
                ))}
              </select>
            </label>
          </div>
          <div className="automations-row">
            <span>Send</span>
            <span className="automations-choice">
              <Repeat size={16} />
              Every day
            </span>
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
          </div>
          <div className="automations-thread">
            {(people.length > 0 || example) && <p>Today · {clockTime(sendAt)}</p>}
            {example && (
              <div className="automations-got">
                <div className="automations-bubble">{example}</div>
              </div>
            )}
            {people.slice(0, SHOWN).map((person, index) => (
              <div key={index} className="automations-got">
                <span>
                  {person.name}
                  <PersonAvatar
                    name={person.name}
                    code={person.code}
                    photo={person.photo}
                    className="automations-face small"
                  />
                </span>
                <div className="automations-bubble">{person.text}</div>
              </div>
            ))}
            {people.length > SHOWN && <p className="more">and {people.length - SHOWN} more</p>}
          </div>
          <MessageBox
            value={message}
            words={template.words}
            disabled={false}
            onChange={setMessage}
          />
        </div>
        {preview && <Tomorrow preview={preview} />}
      </div>
      {asking === 'test' && (
        <TestDialog
          send={(to) => sendTest(template.id, written, from, to)}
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
