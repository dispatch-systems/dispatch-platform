import { useState } from 'react';
import { createPortal } from 'react-dom';
import { Send } from 'lucide-react';
import { phoneText } from '../../../core/shell/frontend/lib/format.js';
import { useAction } from '../../../core/shell/frontend/runtime/useAction.js';
import { Modal } from '../../../core/shell/frontend/ui/index.js';
import { sendTest, useSample } from '../api/client.js';
import type { AutomationsOverview, Destination } from '../api/index.js';

interface Props {
  template: string;
  message: string;
  overview: AutomationsOverview;
  delivery: Destination;
}

function sources({ overview, delivery: d }: Props) {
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
  const { phone, workspace } = sources(props);
  return (
    <>
      <button
        type="button"
        disabled={!props.message.trim() || (!phone && !workspace)}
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
  const { template, message, delivery, close } = props;
  const { phone, workspace } = sources(props);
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
