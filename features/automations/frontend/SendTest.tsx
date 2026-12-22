import { useState, type ReactNode } from 'react';
import { createPortal } from 'react-dom';
import { Send } from 'lucide-react';
import { randomId } from '../../../core/shell/frontend/lib/random-id.js';
import { phoneText } from '../../../core/shell/frontend/lib/format.js';
import { useAction } from '../../../core/shell/frontend/runtime/useAction.js';
import { Modal, SearchInput } from '../../../core/shell/frontend/ui/index.js';
import { sendEmployeeTest, sendTest, usePreview, useSample } from '../api/client.js';
import { recipients, ScheduleState } from './Review.js';
import { MessagePreview } from './Roster.js';
import { ready } from './Delivery.js';
import { fullDay, reasons } from './format.js';
import type { AutomationsOverview, AutomationInput, Destination } from '../api/index.js';

interface Props {
  draft: AutomationInput & { template: string; id?: string };
  overview: AutomationsOverview;
}

function sources(overview: AutomationsOverview, d: Destination) {
  const phone =
    d.method !== 'slack' ? overview.phones.find((p) => p.id === d.phone && p.mayText) : undefined;
  const workspace =
    d.method !== 'sms' && d.sender.trim() && overview.mayChat
      ? overview.workspaces.find((w) => w.id === d.team)
      : undefined;
  return { phone, workspace };
}

export function SendTest(props: Props) {
  const [open, setOpen] = useState(false);
  const { overview, draft } = props;
  const { phone, workspace } = sources(overview, draft.options.delivery);
  const custom = draft.options.overrides.some(({ delivery }) => {
    const other = sources(overview, delivery);
    return other.phone || other.workspace;
  });
  return (
    <>
      <button
        type="button"
        disabled={!draft.message.trim() || (!phone && !workspace && !custom)}
        onClick={() => setOpen(true)}
      >
        <Send size={16} />
        Send test
      </button>
      {open && createPortal(<TestDialog {...props} close={() => setOpen(false)} />, document.body)}
    </>
  );
}

function TestDialog(props: Props & { close: () => void }) {
  const [sample, setSample] = useState(false);
  const { draft, overview, close } = props;
  const {
    template,
    message,
    options: { delivery },
  } = draft;
  const { phone, workspace } = sources(overview, delivery);
  const tabs = (busy: boolean) => (
    <div className="automations-method">
      <button type="button" disabled={busy} aria-pressed={!sample} onClick={() => setSample(false)}>
        Employee schedule
      </button>
      <button
        type="button"
        disabled={busy || (!phone && !workspace)}
        aria-pressed={sample}
        onClick={() => setSample(true)}
      >
        Sample message
      </button>
    </div>
  );
  return sample ? (
    <SampleTest {...{ template, message, delivery, close, phone, workspace, tabs }} />
  ) : (
    <EmployeeTest {...props} tabs={tabs} />
  );
}

function SampleTest({
  template,
  message,
  delivery,
  close,
  phone,
  workspace,
  tabs,
}: ReturnType<typeof sources> & {
  template: string;
  message: string;
  delivery: Destination;
  close: () => void;
  tabs: (busy: boolean) => ReactNode;
}) {
  const [slack, setSlack] = useState(!!workspace);
  const [to, setTo] = useState('');
  const sample = useSample(message);
  const recipient = to.trim();
  const valid = slack ? workspace?.members.some((m) => m.id === recipient) : phone && !!recipient;
  const send = useAction(
    async () => {
      if (slack && workspace) {
        await sendTest(template, message, '', recipient, {
          team: workspace.id,
          sender: delivery.sender.trim(),
        });
      } else if (!slack && phone) {
        await sendTest(template, message, phone.id, recipient);
      }
    },
    { success: 'Test queued', inline: true },
  );
  const from = slack
    ? workspace && delivery.sender.trim() + ' · ' + workspace.name
    : phone && phone.name + ' · ' + phoneText(phone.number);
  const ready = valid && !send.busy && sample.data?.example.trim() && !sample.error;
  return (
    <Modal title="Send test" onClose={close} dismissible={!send.busy}>
      <form
        className="automations-test"
        onSubmit={async (e) => {
          e.preventDefault();
          if (ready && (await send.run())) close();
        }}
      >
        {tabs(send.busy)}
        {delivery.method === 'fallback' && (
          <div className="automations-method">
            <button
              type="button"
              disabled={!workspace || send.busy}
              aria-pressed={slack}
              onClick={() => {
                if (!slack) {
                  setTo('');
                  setSlack(true);
                }
              }}
            >
              Slack DM
            </button>
            <button
              type="button"
              disabled={!phone || send.busy}
              aria-pressed={!slack}
              onClick={() => {
                if (slack) {
                  setTo('');
                  setSlack(false);
                }
              }}
            >
              Text (SMS)
            </button>
          </div>
        )}
        <div className="automations-test-from">
          <b>From</b> {from ?? 'Unavailable'}
          {!slack && phone && !phone.online && (
            <span className="automations-pill offline">Offline</span>
          )}
        </div>
        {slack ? (
          <label>
            Slack recipient
            <select
              required
              disabled={send.busy}
              value={to}
              onChange={(e) => setTo(e.target.value)}
            >
              <option value="">
                {workspace?.members.length ? 'Choose a member' : 'No members available'}
              </option>
              {workspace?.members.map((m) => (
                <option key={m.id} value={m.id}>
                  {m.label} · {m.id}
                </option>
              ))}
            </select>
          </label>
        ) : (
          <label>
            Phone number
            <input
              type="tel"
              required
              autoComplete="off"
              maxLength={32}
              disabled={send.busy}
              value={to}
              onChange={(e) => setTo(e.target.value)}
            />
          </label>
        )}
        {sample.error ? (
          <div className="automations-between">
            <span className="form-error">Couldn’t load sample</span>
            <button type="button" onClick={sample.refresh}>
              Retry
            </button>
          </div>
        ) : (
          <div className="automations-thread">
            <b>Sample message</b>
            <div className="automations-body">{sample.data?.example ?? 'Loading…'}</div>
          </div>
        )}
        {send.error && (
          <p className="form-error" role="alert">
            {send.error}
          </p>
        )}
        <div className="form-actions">
          <button type="button" disabled={send.busy} onClick={close}>
            Cancel
          </button>
          <button type="submit" className="primary" disabled={!ready}>
            Send test
          </button>
        </div>
      </form>
    </Modal>
  );
}

export function EmployeeTest({
  draft,
  overview,
  initial,
  close,
  tabs,
}: Props & {
  initial?: string;
  close: () => void;
  tabs?: (busy: boolean) => ReactNode;
}) {
  const { template, id = '', options, message, backups } = draft;
  const covers = overview.templates.find((each) => each.id === template)?.covers ?? 'tomorrow';
  // A daily reminder's test always covers tomorrow; a weekly one's, the week it sends next.
  const sendAt = covers !== 'tomorrow' && draft.enabled ? draft.sendAt : '';
  const { data, error, refresh } = usePreview(
    message,
    backups,
    template,
    options.names,
    options.daysOff,
    sendAt,
    options.weekday,
    id,
  );
  const [code, setCode] = useState(initial ?? '');
  const [query, setQuery] = useState('');
  const [request] = useState(randomId);
  const rows = recipients(data?.people ?? [], options, overview);
  const selected = rows.find((row) => row.person.code === code);
  const matches = rows
    .filter(
      (row) =>
        row.person.code && row.person.name.toLowerCase().includes(query.trim().toLowerCase()),
    )
    .sort((a, b) => a.person.name.localeCompare(b.person.name));
  const valid = !error && data?.read && !data.incomplete;
  const canSend =
    valid && data.canTest && !!message.trim() && selected?.mayTest && ready(selected.status);
  const send = useAction(
    async (retry: boolean) => {
      if (retry) {
        refresh();
        return;
      }
      if (!canSend) throw new Error('Review the employee again.');
      await sendEmployeeTest({
        id,
        template,
        message,
        backups,
        sendAt,
        options: { ...options, delivery: selected.d, overrides: [] },
        code,
        revision: selected.person.revision,
        request,
        source: selected.source ?? '',
        channel: selected.channel,
      });
    },
    { success: (retry) => (retry ? '' : 'Test queued'), inline: true },
  );
  const name = selected?.person.name;
  const dialog = (
    <Modal title={initial && name ? name : 'Send test'} onClose={close} dismissible={!send.busy}>
      <div className="automations-test">
        {tabs?.(send.busy)}
        <ScheduleState preview={data} error={error} retry={refresh} />
        {valid && data.people.length > 0 && (
          <>
            {!initial && (
              <>
                {(rows.length > 8 || query) && (
                  <SearchInput
                    type="search"
                    label="Search employees"
                    placeholder="Search employees"
                    value={query}
                    onChange={(value) => {
                      if (!send.busy) {
                        setQuery(value);
                        setCode('');
                      }
                    }}
                  />
                )}
                <label>
                  Employee
                  <select
                    value={code}
                    disabled={send.busy}
                    onChange={(e) => setCode(e.target.value)}
                  >
                    <option value="">
                      {matches.length ? 'Choose an employee' : 'No matching employees'}
                    </option>
                    {matches.map((row) => (
                      <option key={row.id} value={row.id}>
                        {row.person.name} · {reasons[row.status] ?? row.status}
                      </option>
                    ))}
                  </select>
                </label>
              </>
            )}
            <span className="muted">
              {fullDay(data.day)}
              {data.day !== data.end && ' – ' + fullDay(data.end)}
            </span>
            {code && !selected && <span role="alert">Employee no longer scheduled</span>}
            {selected && (
              <div className="automations-detail">
                {!ready(selected.status) ? (
                  <span className="automations-warning">
                    {reasons[selected.status] ?? selected.status}
                  </span>
                ) : (
                  <>
                    {selected.offline && (
                      <span className="automations-warning">Sending phone offline</span>
                    )}
                    <dl>
                      <dt>From</dt>
                      <dd>{selected.sender}</dd>
                      <dt>To</dt>
                      <dd>
                        {selected.status} · {selected.destination}
                      </dd>
                    </dl>
                    {!selected.mayTest && (
                      <span className="form-error">You can’t send a test from this sender.</span>
                    )}
                  </>
                )}
                <div className="automations-thread">
                  <MessagePreview
                    text={selected.person.text}
                    slack={selected.status === 'Slack'}
                    sender={selected.d.sender}
                  />
                </div>
              </div>
            )}
          </>
        )}
        {send.error && (
          <div role="alert" className="form-error">
            {send.error}
          </div>
        )}
        <div className="form-actions">
          <button type="button" disabled={send.busy} onClick={close}>
            Cancel
          </button>
          {send.error ||
          (!error && data && (!valid || !data.people.length || (code && !selected))) ? (
            <button type="button" disabled={send.busy} onClick={() => void send.run(true)}>
              Refresh schedule
            </button>
          ) : (
            <button
              type="button"
              className="primary"
              disabled={!canSend || send.busy}
              onClick={async () => {
                if (await send.run(false)) close();
              }}
            >
              {name ? 'Send test to ' + name.split(' ')[0] : 'Send test'}
            </button>
          )}
        </div>
      </div>
    </Modal>
  );
  return initial ? createPortal(dialog, document.body) : dialog;
}
