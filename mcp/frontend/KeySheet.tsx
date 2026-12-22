import { useState } from 'react';
import { Ban } from 'lucide-react';
import type {
  AgentDsp,
  AgentKey,
  AgentKeyCreated,
  AgentKeyRequest,
  AgentTool,
} from '../api/index.js';
import { Badge, Modal, SaveChangesDialog } from '../../core/shell/frontend/ui/index.js';
import { useAction } from '../../core/shell/frontend/runtime/useAction.js';
import { createAgentKey, updateAgentKey } from '../api/client.js';
import {
  blankKey,
  changes,
  gainsChange,
  withinChangingLimit,
  expiryChoicesFor,
  expiryOf,
  lastChangingDay,
  knownApp,
  lastUsedText,
  requestOf,
  sameRequest,
  type ExpiryChoice,
} from './agents.js';
import { dateFormatter } from '../../core/shell/frontend/lib/date-format.js';
import { AppIcon } from './AppIcon.js';
import { DspReach } from './KeyChoices.js';
import { RevokeDialog } from './RevokeDialog.js';
import { ToolChoices } from './ToolChoices.js';

const day = (value: string | null) =>
  value
    ? dateFormatter('en-US', { month: 'short', day: 'numeric', year: 'numeric' }).format(
        new Date(value),
      )
    : 'Never';

/**
 * Makes a key, or changes a key or a connected app: where it reaches, the tools it may use, and
 * a key's expiry. Edits leave only through Save or Discard; closing the tab drops them silently.
 */
export function KeySheet({
  dsps,
  tools,
  existing,
  close,
  created,
  changed,
}: {
  dsps: AgentDsp[];
  tools: AgentTool[];
  existing?: AgentKey;
  close: () => void;
  created: (made: AgentKeyCreated) => void;
  changed: () => void;
}) {
  const noun = existing?.kind === 'app' ? 'app' : 'key';
  const start = existing ? requestOf(existing) : blankKey(tools);
  const [form, setForm] = useState<AgentKeyRequest>(start);
  const [chosen, setExpiry] = useState<ExpiryChoice | 'keep'>(existing ? 'keep' : '90');
  const [date, setDate] = useState('');
  const [confirming, setConfirming] = useState(false);
  const [revoking, setRevoking] = useState(false);
  const set = (change: Partial<AgentKeyRequest>) =>
    setForm((current) => ({ ...current, ...change }));
  // A key that may change something ends within 90 days. One that already could keeps the
  // expiry it has, and so does one given another such tool whose expiry is already within them.
  const changing = existing?.kind !== 'app' && changes(form.tools);
  const keeps =
    !changing ||
    (existing !== undefined &&
      (!gainsChange(existing.tools, form.tools) || withinChangingLimit(existing.expiresAt)));
  const choices = expiryChoicesFor(changing);
  const expiry =
    (chosen === 'keep' && keeps) || choices.some(([choice]) => choice === chosen) ? chosen : '90';
  const expiresAt = expiry === 'keep' ? (existing?.expiresAt ?? null) : expiryOf(expiry, date);
  const request = { ...form, name: form.name.trim(), expiresAt };
  const dirty =
    !sameRequest({ ...request, expiresAt: start.expiresAt }, start) ||
    expiry !== (existing ? 'keep' : '90');
  const ready =
    request.name.length > 0 &&
    (request.allDsps || request.dsps.length > 0) &&
    (expiry !== 'date' || (Boolean(date) && (!changing || date <= lastChangingDay())));
  const leave = () => (dirty ? setConfirming(true) : close());
  const save = useAction(
    async () => {
      if (existing) {
        await updateAgentKey(existing.id, request);
        changed();
      } else created(await createAgentKey(request));
    },
    { success: existing ? (noun === 'app' ? 'App updated' : 'Key updated') : undefined },
  );
  const days = (choice: ExpiryChoice) =>
    ['7', '30', '90', '365'].includes(choice) ? ` · ${day(expiryOf(choice, ''))}` : '';

  const app = existing?.kind === 'app' ? existing : null;
  return (
    <Modal variant="sheet" title={existing ? existing.name : 'New key'} onClose={leave}>
      <form
        className="agents-form agents-sheet"
        onSubmit={(event) => {
          event.preventDefault();
          if (ready && (dirty || !existing)) void save.run();
        }}
      >
        {app ? (
          <dl className="agents-facts">
            <dt>App</dt>
            <dd className="agents-named">
              {/* Only recognized published metadata gets an app logo. */}
              <AppIcon app={app.client?.known ? knownApp(app.client) : null} />
              <bdi>{app.client?.name ?? 'Unknown app'}</bdi>
              <Badge value={app.client?.known ? 'recognized' : 'unrecognized'}>
                {app.client?.known ? 'Recognized app' : 'Unrecognized app'}
              </Badge>
            </dd>
            <dt>Connected</dt>
            <dd>{day(app.createdAt)}</dd>
            <dt>Last used</dt>
            <dd>
              {lastUsedText(app.lastUsedAt)}
              {app.lastClient && ` · ${app.lastClient}`}
            </dd>
          </dl>
        ) : (
          existing && (
            <dl className="agents-facts">
              <dt>Key</dt>
              <dd className="agents-mono">…{existing.hint}</dd>
              <dt>Created</dt>
              <dd>{day(existing.createdAt)}</dd>
              <dt>Last used</dt>
              <dd>
                {lastUsedText(existing.lastUsedAt)}
                {existing.lastClient && ` · ${existing.lastClient}`}
              </dd>
            </dl>
          )
        )}
        <label>
          Name
          <input
            name="name"
            required
            maxLength={80}
            placeholder="Laptop – Claude Code"
            value={form.name}
            onChange={(event) => set({ name: event.target.value })}
          />
        </label>
        <DspReach dsps={dsps} form={form} set={set} />
        <ToolChoices tools={tools} form={form} set={set} />
        {!app && (
          <div className="agents-expiry">
            <label>
              Expires
              <select
                value={expiry}
                onChange={(event) => setExpiry(event.target.value as ExpiryChoice | 'keep')}
              >
                {existing && keeps && (
                  <option value="keep">No change · {day(existing.expiresAt)}</option>
                )}
                {choices.map(([choice, label]) => (
                  <option key={choice} value={choice}>
                    {label}
                    {days(choice)}
                  </option>
                ))}
              </select>
            </label>
            {expiry === 'date' && (
              <input
                type="date"
                aria-label="Expiry date"
                required
                max={changing ? lastChangingDay() : undefined}
                value={date}
                onChange={(event) => setDate(event.target.value)}
              />
            )}
          </div>
        )}
        {existing ? (
          <div className="agents-actions">
            <button type="button" className="danger" onClick={() => setRevoking(true)}>
              <Ban size={16} />
              Revoke {noun}
            </button>
            <button className="primary" disabled={!ready || !dirty || save.busy}>
              Save changes
            </button>
          </div>
        ) : (
          <div className="form-actions">
            <button type="button" onClick={leave}>
              Cancel
            </button>
            <button className="primary" disabled={!ready || save.busy}>
              Create key
            </button>
          </div>
        )}
      </form>
      {confirming && (
        <SaveChangesDialog
          saveable={ready && !save.busy}
          discard={close}
          save={save.run}
          stay={() => setConfirming(false)}
        >
          {existing ? `This ${noun} has unsaved changes.` : 'This key hasn’t been created yet.'}
        </SaveChangesDialog>
      )}
      {revoking && existing && (
        <RevokeDialog
          agentKey={existing}
          noun={noun}
          close={() => setRevoking(false)}
          revoked={changed}
        />
      )}
    </Modal>
  );
}
