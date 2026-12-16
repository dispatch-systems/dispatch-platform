import { useState } from 'react';
import { AlertTriangle, ChevronRight } from 'lucide-react';
import { PersonAvatar } from '../../../core/shell/frontend/runtime/PersonAvatar.js';
import { Modal } from '../../../core/shell/frontend/ui/index.js';
import type {
  AutomationsOverview,
  Destination,
  Options,
  Preview,
  PreviewPerson,
} from '../api/index.js';
import { Delivery, ready, result } from './Delivery.js';
import { fullDay } from './format.js';

function parts(body: string) {
  const count = Array.from(body).length;
  const ascii = Array.from(body).every((c) => c.charCodeAt(0) < 128);
  return count <= (ascii ? 160 : 70) ? 1 : Math.ceil(count / (ascii ? 153 : 67));
}

export function recipients(
  people: PreviewPerson[],
  options: Options,
  overview: AutomationsOverview,
) {
  const custom = new Map(options.overrides.map((o) => [o.code, o.delivery]));
  return people.map((person, index) => {
    const override = person.code ? custom.get(person.code) : undefined;
    const d = override ?? options.delivery;
    const status = result(d, person, overview);
    const phone = overview.phones.find((p) => p.id === d.phone);
    const offline = status.startsWith('SMS') && phone?.online === false;
    const reply =
      status === 'Slack' ? overview.workspaces.find((t) => t.id === d.team)?.name : phone?.name;
    return {
      person,
      id: person.code ?? String(index),
      custom: !!override,
      d,
      status,
      offline,
      reply,
    };
  });
}
type Rows = ReturnType<typeof recipients>;

export function Issues({ rows, show }: { rows: Rows; show?: () => void }) {
  const offline = rows.filter((r) => r.offline);
  const skipped = rows.filter((r) => !ready(r.status)).length;
  if (!offline.length && !skipped) return null;
  const phones = [...new Set(offline.map((r) => r.reply))].join(', ');
  return (
    <div role="status" className="automations-warning">
      <AlertTriangle size={17} />
      <span>
        {[
          offline.length ? phones + ' offline · ' + offline.length + ' SMS affected' : '',
          skipped ? skipped + ' skipped' : '',
        ]
          .filter(Boolean)
          .join(' · ')}
      </span>
      {show && (
        <button className="text-button" onClick={show}>
          Review drivers
        </button>
      )}
    </div>
  );
}

export function ScheduleState({
  preview,
  error,
  retry,
}: {
  preview?: Preview;
  error: string;
  retry: () => void;
}) {
  if (error)
    return (
      <div className="automations-between">
        <span className="form-error">Couldn’t load schedule</span>
        <button onClick={retry}>Retry</button>
      </div>
    );
  if (!preview) return <p role="status">Loading schedule…</p>;
  if (!preview.read) return <p>No schedule yet</p>;
  if (preview.incomplete)
    return <p className="form-error">Not sending · Week unpublished or empty</p>;
  if (!preview.people.length) return <p>Nobody scheduled</p>;
  return null;
}

export function Review({
  rows,
  preview,
  options,
  show,
}: {
  rows: Rows;
  preview: Preview;
  options: Options;
  show?: () => void;
}) {
  const [picked, setPicked] = useState('');
  const current = rows.find((r) => r.id === picked) ?? rows[0];
  const text = current?.person.text ?? preview.example;
  const d = current?.d ?? options.delivery;
  const slack = current && ready(current.status) ? current.status === 'Slack' : d.method !== 'sms';
  const counts = [
    rows.filter((r) => r.status === 'Slack').length + ' Slack',
    rows.filter((r) => r.status.startsWith('SMS')).length + ' SMS',
  ];
  const day =
    fullDay(preview.day) + (preview.end === preview.day ? '' : ' – ' + fullDay(preview.end));
  return (
    <>
      {show && (
        <div className="automations-between">
          <div>
            <h2>{day}</h2>
            {rows.length > 0 && !preview.incomplete && <small>{counts.join(' · ')}</small>}
          </div>
          <button className="text-button" onClick={show}>
            Review drivers
          </button>
        </div>
      )}
      {show && !preview.incomplete && <Issues rows={rows} />}
      {current && (
        <label>
          Preview for
          <select value={current.id} onChange={(e) => setPicked(e.target.value)}>
            {rows.map((r) => (
              <option value={r.id} key={r.id}>
                {r.person.name} · {r.status}
              </option>
            ))}
          </select>
        </label>
      )}
      <div className="automations-thread">
        <p>
          {!current
            ? 'Example'
            : !ready(current.status)
              ? 'Skipped · ' + current.status
              : 'Replies to ' +
                (slack ? 'Dispatch · ' : '') +
                current.reply +
                (current.offline ? ' · Offline' : '')}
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
    </>
  );
}

export function Drivers({
  rows,
  options,
  update,
  overview,
  weekly,
}: {
  rows: Rows;
  options: Options;
  update: (o: Options) => void;
  overview: AutomationsOverview;
  weekly: boolean;
}) {
  const [search, setSearch] = useState('');
  const [editing, setEditing] = useState<{ code: string; draft: Destination }>();
  const selected = rows.find((r) => editing && r.person.code === editing.code);
  const missing = options.overrides.filter((o) => !rows.some((r) => r.person.code === o.code));
  function apply(code: string, delivery?: Destination) {
    const overrides = options.overrides.filter((o) => o.code !== code);
    if (delivery) overrides.push({ code, delivery });
    update({ ...options, overrides });
    setEditing(undefined);
  }
  const visible = rows.filter((r) =>
    r.person.name.toLowerCase().includes(search.trim().toLowerCase()),
  );
  return (
    <>
      {(rows.length > 8 || search) && (
        <input
          type="search"
          aria-label="Find driver"
          placeholder="Find driver"
          value={search}
          onChange={(e) => setSearch(e.target.value)}
        />
      )}
      {visible.length > 0 ? (
        <div className="automations-list automations-drivers">
          {visible.map(({ person, id, status, custom, offline, d }) => (
            <button
              key={id}
              disabled={!person.code}
              onClick={() => setEditing({ code: id, draft: d })}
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
              <small className={offline || !ready(status) ? 'amiss' : ''}>
                {status}
                {offline ? ' · Offline' : ''}
              </small>
              {person.code && <ChevronRight size={17} />}
            </button>
          ))}
        </div>
      ) : (
        search && <p>No matching drivers</p>
      )}
      {missing.map((o) => (
        <div key={o.code} className="automations-between">
          <small>Outside preview · {o.code}</small>
          <button className="text-button" onClick={() => apply(o.code)}>
            Use default
          </button>
        </div>
      ))}
      {selected && editing && (
        <Modal title={selected.person.name} onClose={() => setEditing(undefined)}>
          <Delivery
            overview={overview}
            person={selected.person}
            value={editing.draft}
            onChange={(draft) => setEditing({ ...editing, draft })}
          />
          <div className="form-actions">
            {selected.custom && (
              <button className="text-button" onClick={() => apply(editing.code)}>
                Use default
              </button>
            )}
            <button onClick={() => setEditing(undefined)}>Cancel</button>
            <button className="primary" onClick={() => apply(editing.code, editing.draft)}>
              Apply
            </button>
          </div>
        </Modal>
      )}
    </>
  );
}
