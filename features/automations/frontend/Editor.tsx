import { useEffect, useState, type ReactNode } from 'react';
import { CalendarClock, Clock, Repeat, Send } from 'lucide-react';
import { PersonAvatar } from '../../../core/shell/frontend/runtime/PersonAvatar.js';
import { useAction } from '../../../core/shell/frontend/runtime/useAction.js';
import { ConfirmDialog, Empty, Modal } from '../../../core/shell/frontend/ui/index.js';
import {
  addAutomation,
  deleteAutomation,
  saveAutomation,
  sendTest,
  usePreview,
} from '../api/client.js';
import type { Automation, Preview, Template } from '../api/index.js';
import { audience } from './AutomationList.js';
import { MessageBox } from './MessageBox.js';
import { clockTime, fullDay } from './format.js';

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
 * An automation being made from `template` or, with `automation`, changed: whom it goes to and
 * when, how it reads to tomorrow's first people, and where its message is written. `heading`
 * draws the page's heading around its actions.
 */
export function Editor({
  template,
  automation,
  heading,
  onDone,
}: {
  template: Template;
  automation?: Automation;
  heading: (actions: ReactNode) => ReactNode;
  onDone: () => void;
}) {
  const [enabled, setEnabled] = useState(automation?.enabled ?? true);
  const [sendAt, setSendAt] = useState(automation?.sendAt ?? template.sendAt);
  const [backups, setBackups] = useState(automation?.backups ?? false);
  const [message, setMessage] = useState(automation?.message ?? template.message);
  const [asking, setAsking] = useState<'test' | 'delete'>();
  const written = message.trim();
  const { data: preview } = usePreview(useSettled(written, 300), backups);
  const save = useAction(async () => {
    const input = { enabled, sendAt, backups, message: written };
    await (automation ? saveAutomation(automation.id, input) : addAutomation(template.id, input));
    onDone();
  });
  const remove = useAction(async () => {
    if (automation) await deleteAutomation(automation.id);
    onDone();
  });
  const texted = preview?.people.filter((person) => person.hasNumber) ?? [];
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
          <button type="button" disabled={!written} onClick={() => setAsking('test')}>
            <Send size={16} />
            Send test
          </button>
          <button
            type="button"
            className="primary"
            disabled={save.busy || !written}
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
            <span>Send</span>
            <span className="automations-choice">
              <Repeat size={16} />
              Every day
            </span>
            at
            <label className="automations-choice">
              <Clock size={16} />
              <input
                type="time"
                aria-label="Time"
                value={sendAt}
                required
                onChange={(event) => event.target.value && setSendAt(event.target.value)}
              />
            </label>
          </div>
          <div className="automations-thread">
            {texted.length > 0 && <p>Today · {clockTime(sendAt)}</p>}
            {texted.slice(0, SHOWN).map((person, index) => (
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
            {texted.length > SHOWN && <p className="more">and {texted.length - SHOWN} more</p>}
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
          send={(to) => sendTest(template.id, written, backups, to)}
          onClose={() => setAsking(undefined)}
        />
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
