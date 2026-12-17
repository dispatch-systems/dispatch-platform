import { MessageSquare, Smartphone } from 'lucide-react';
import { phoneText } from '../../../core/shell/frontend/lib/format.js';
import { reasons } from './format.js';
import type { AutomationsOverview, Destination, PreviewPerson } from '../api/index.js';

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

function unavailable(person: PreviewPerson, number: string) {
  if (!number) return person.numberIssue ?? 'no_number';
  return Object.hasOwn(person.blockedNumbers, number)
    ? (person.blockedNumbers[number] ?? 'number_changed')
    : 'number_changed';
}

export function result(d: Destination, p: PreviewPerson, overview: AutomationsOverview) {
  if (!p.text.trim()) return 'Empty message';
  if (Array.from(p.text).length > 1000) return 'Too long';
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
  if (!p.numbers.some((n) => !d.number || d.number === n.id)) return unavailable(p, d.number);
  return d.method === 'fallback' ? 'SMS fallback' : 'SMS';
}
export const ready = (status: string) => ['Slack', 'SMS', 'SMS fallback'].includes(status);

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
            Send as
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
            Text drivers without a Slack match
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
                  {person.numbers.length
                    ? 'Default · ' + person.numbers[0]?.label
                    : reasons[person.numberIssue ?? 'no_number']}
                </option>
                {d.number && !person.numbers.some((n) => n.id === d.number) && (
                  <option value={d.number} disabled>
                    {reasons[unavailable(person, d.number)]}
                  </option>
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
