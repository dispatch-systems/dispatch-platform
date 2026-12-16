import { useState } from 'react';
import { MessageSquare, Smartphone } from 'lucide-react';
import { phoneText } from '../../../core/shell/frontend/lib/format.js';
import { PersonAvatar } from '../../../core/shell/frontend/runtime/PersonAvatar.js';
import type {
  AutomationsOverview,
  Destination,
  Options,
  Preview,
  PreviewPerson,
} from '../api/index.js';
import { fullDay } from './format.js';

export const weekdays = [
  'Sunday',
  'Monday',
  'Tuesday',
  'Wednesday',
  'Thursday',
  'Friday',
  'Saturday',
];

export function available(d: Destination, overview: AutomationsOverview) {
  return (
    (d.method === 'sms' ||
      (Boolean(d.sender.trim()) && overview.workspaces.some((t) => t.id === d.team))) &&
    (d.method === 'slack' || overview.phones.some((p) => p.id === d.phone))
  );
}

function result(d: Destination, p: PreviewPerson, overview: AutomationsOverview) {
  if (d.method !== 'sms') {
    if (!d.sender.trim()) return 'No sender';
    if (!overview.workspaces.some((t) => t.id === d.team)) return 'No workspace';
    const matched = p.accounts.filter(
      (a) => a.team === d.team && (!d.account || a.id === d.account),
    );
    if (matched.length === 1) return 'Slack';
    if (matched.length > 1) return 'Choose account';
    if (d.method !== 'fallback' || d.account) return 'No Slack match';
  }
  if (!overview.phones.some((t) => t.id === d.phone)) return 'No sender';
  if (!p.numbers.some((n) => !d.number || d.number === n.id)) return 'No number';
  if (Array.from(p.text).length > 1000) return 'Too long';
  return d.method === 'fallback' ? 'SMS fallback' : 'SMS';
}
const ready = (status: string) => ['Slack', 'SMS', 'SMS fallback'].includes(status);

interface Props {
  overview: AutomationsOverview;
  value: Destination;
  onChange: (d: Destination) => void;
  person?: PreviewPerson;
}
export function Delivery({ overview, value: d, onChange, person }: Props) {
  const { phones, workspaces } = overview;
  const change = (patch: Partial<Destination>) => onChange({ ...d, ...patch });
  const accounts = person?.accounts.filter((a) => a.team === d.team) ?? [];
  const team = workspaces.find((t) => t.id === d.team);
  const from = phones.find((t) => t.id === d.phone);
  return (
    <div className="automations-delivery">
      <div className="automations-method">
        {(['slack', 'sms'] as const).map((m) => (
          <button
            key={m}
            type="button"
            aria-pressed={m === 'sms' ? d.method === 'sms' : d.method !== 'sms'}
            onClick={() =>
              change({ method: m === 'slack' && d.method === 'fallback' ? 'fallback' : m })
            }
          >
            {m === 'sms' ? <Smartphone size={16} /> : <MessageSquare size={16} />}
            {m === 'sms' ? 'Text (SMS)' : 'Slack DM'}
          </button>
        ))}
      </div>
      {d.method !== 'sms' && (
        <>
          <label>
            Workspace
            <select
              value={team?.id ?? ''}
              onChange={(e) => change({ team: e.target.value, account: '' })}
            >
              {!team && (
                <option value="">
                  {workspaces.length ? 'Choose workspace' : 'No connected workspace'}
                </option>
              )}
              {workspaces.map((t) => (
                <option key={t.id} value={t.id}>
                  {t.name}
                </option>
              ))}
            </select>
          </label>
          {person && (
            <label>
              Slack account
              <select value={d.account} onChange={(e) => change({ account: e.target.value })}>
                <option value="">
                  {accounts.length === 1
                    ? accounts[0]?.label
                    : accounts.length
                      ? 'Choose account'
                      : 'No Slack match'}
                </option>
                {d.account && !accounts.some((a) => a.id === d.account) && (
                  <option value={d.account}>Unavailable</option>
                )}
                {accounts.map((a) => (
                  <option key={a.id} value={a.id}>
                    {a.label} · {a.id}
                  </option>
                ))}
              </select>
            </label>
          )}
          <label>
            From
            <input
              maxLength={64}
              value={d.sender}
              onChange={(e) => change({ sender: e.target.value })}
            />
          </label>
          <label className="automations-check">
            <input
              type="checkbox"
              checked={d.method === 'fallback'}
              onChange={(e) => change({ method: e.target.checked ? 'fallback' : 'slack' })}
            />
            Text if no Slack match
          </label>
        </>
      )}
      {d.method !== 'slack' && (
        <>
          {person && (
            <label>
              Text to
              <select value={d.number} onChange={(e) => change({ number: e.target.value })}>
                <option value="">
                  {person.numbers.length ? 'Default · ' + person.numbers[0]?.label : 'No number'}
                </option>
                {d.number && !person.numbers.some((n) => n.id === d.number) && (
                  <option value={d.number}>Unavailable</option>
                )}
                {person.numbers.map((n) => (
                  <option key={n.id} value={n.id}>
                    {n.label}
                  </option>
                ))}
              </select>
            </label>
          )}
          <label>
            Text from
            <select value={from?.id ?? ''} onChange={(e) => change({ phone: e.target.value })}>
              {!from && <option value="">Choose a phone</option>}
              {phones.map((p) => (
                <option key={p.id} value={p.id}>
                  {p.name} · {phoneText(p.number)}
                  {p.online ? '' : ' · Offline'}
                </option>
              ))}
            </select>
          </label>
        </>
      )}
    </div>
  );
}

function parts(body: string) {
  const count = Array.from(body).length;
  const ascii = Array.from(body).every((c) => c.charCodeAt(0) < 128);
  return count <= (ascii ? 160 : 70) ? 1 : Math.ceil(count / (ascii ? 153 : 67));
}

export function Recipients({
  preview,
  options,
  overview,
  update,
  weekly,
}: {
  preview: Preview;
  options: Options;
  overview: AutomationsOverview;
  update: (o: Options) => void;
  weekly: boolean;
}) {
  const [picked, setPicked] = useState<string>();
  const [search, setSearch] = useState('');
  const rows = preview.people.map((person, i) => {
    const custom = options.overrides.find((o) => o.code === person.code);
    const d = custom?.delivery ?? options.delivery;
    return { person, custom, d, status: result(d, person, overview), id: person.code ?? String(i) };
  });
  const visible = rows.filter((r) =>
    r.person.name.toLowerCase().includes(search.trim().toLowerCase()),
  );
  const selected = visible.find((r) => r.id === picked) ?? visible[0];
  const text = selected?.person.text ?? preview.example;
  const d = selected?.d ?? options.delivery;
  const slack = selected
    ? selected.status === 'Slack' || (!ready(selected.status) && d.method !== 'sms')
    : d.method !== 'sms';
  const reset = (delivery?: Destination) => {
    const code = selected?.person.code;
    if (!code) return;
    const overrides = options.overrides.filter((o) => o.code !== code);
    if (delivery) overrides.push({ code, delivery });
    update({ ...options, overrides });
  };
  const reply = slack
    ? overview.workspaces.find((t) => t.id === d.team)?.name
    : overview.phones.find((t) => t.id === d.phone)?.name;
  const missing = options.overrides.filter((o) => !rows.some((r) => r.person.code === o.code));
  return (
    <aside className="automations-panel">
      <div className="automations-recipients">
        <div className="automations-between">
          <h2>
            {weekly ? fullDay(preview.day) + ' – ' + fullDay(preview.end) : fullDay(preview.day)}
          </h2>
          {preview.read && !preview.incomplete && (
            <span className="automations-pill blue">
              {rows.filter((r) => ready(r.status)).length} of {rows.length} ready
            </span>
          )}
        </div>
        {!preview.read ? (
          <p>No schedule yet</p>
        ) : preview.incomplete ? (
          <p className="form-error">Not sending · Week unpublished or empty</p>
        ) : !rows.length ? (
          <p>Nobody scheduled</p>
        ) : null}
        {(rows.length > 8 || search) && (
          <input
            type="search"
            aria-label="Find driver"
            placeholder="Find driver"
            value={search}
            onChange={(e) => setSearch(e.target.value)}
          />
        )}
        <div className="automations-driver-list">
          {visible.map(({ person, id, status, custom }) => (
            <button
              key={id}
              type="button"
              aria-pressed={selected?.id === id}
              onClick={() => setPicked(id)}
            >
              <PersonAvatar
                name={person.name}
                code={person.code}
                photo={person.photo}
                className="automations-face"
              />
              <span>
                {person.name}
                <small>
                  {weekly
                    ? person.shifts + (person.shifts === 1 ? ' shift' : ' shifts')
                    : person.start}
                  {custom ? ' · Custom' : ''}
                </small>
              </span>
              <small className={ready(status) ? '' : 'amiss'}>{status}</small>
            </button>
          ))}
        </div>
        {missing.map((o) => (
          <div key={o.code} className="automations-between">
            <small>Outside preview · {o.code}</small>
            <button
              className="text-button"
              onClick={() =>
                update({ ...options, overrides: options.overrides.filter((v) => v !== o) })
              }
            >
              Use default
            </button>
          </div>
        ))}
      </div>
      {selected?.person.code && (
        <div className="automations-person">
          <div className="automations-between">
            <h2>{selected.person.name}</h2>
            {selected.custom ? (
              <button className="text-button" onClick={() => reset()}>
                Use default
              </button>
            ) : (
              <button className="text-button" onClick={() => reset({ ...d })}>
                Customize
              </button>
            )}
          </div>
          {selected.custom && (
            <Delivery overview={overview} person={selected.person} value={d} onChange={reset} />
          )}
        </div>
      )}
      <div className="automations-thread">
        <p>
          {!selected ? 'Example · ' : ''}
          {selected && !ready(selected.status)
            ? 'Skipped · ' + selected.status
            : reply
              ? 'Replies to ' + (slack ? 'Dispatch · ' : '') + reply
              : slack
                ? 'Slack'
                : 'SMS'}
        </p>
        {slack ? (
          <div className="automations-slack">
            <strong>{d.sender}</strong> <small>APP</small>
            <div>{text}</div>
          </div>
        ) : (
          <div className="automations-got">
            <div className="automations-bubble">{text}</div>
            <small>
              {parts(text)} SMS {parts(text) === 1 ? 'part' : 'parts'}
            </small>
          </div>
        )}
      </div>
    </aside>
  );
}
