import { useState } from 'react';
import { ChevronDown, ChevronRight } from 'lucide-react';
import { phoneText } from '../../../core/shell/frontend/lib/format.js';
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
    const team = overview.workspaces.find((t) => t.id === d.team);
    const slack = status === 'Slack';
    const account = person.accounts.find(
      (a) => a.team === d.team && (!d.account || d.account === a.id),
    );
    const number = person.numbers.find((n) => !d.number || d.number === n.id);
    const destination = slack ? account?.label : number?.label;
    const sender = slack
      ? d.sender.trim() + ' · ' + team?.name
      : phone && phone.name + ' · ' + phoneText(phone.number);
    return {
      person,
      id: person.code ?? String(index),
      custom: !!override,
      d,
      status,
      offline,
      destination,
      sender,
    };
  });
}
type Rows = ReturnType<typeof recipients>;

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

function MessagePreview({ text, slack, sender }: { text: string; slack: boolean; sender: string }) {
  return slack ? (
    <div className="automations-slack">
      <strong>{sender}</strong> <small>APP</small>
      <div>{text}</div>
    </div>
  ) : (
    <div className="automations-got">
      <div className="automations-bubble">{text}</div>
      <small>
        {parts(text)} SMS {parts(text) === 1 ? 'part' : 'parts'}
      </small>
    </div>
  );
}

export function Review({ options, text }: { options: Options; text: string }) {
  return (
    <div className="automations-thread">
      <p>Example</p>
      <MessagePreview
        text={text}
        slack={options.delivery.method !== 'sms'}
        sender={options.delivery.sender}
      />
    </div>
  );
}

function Recipient({ row }: { row: Rows[number] }) {
  const { person, status, sender, destination, offline, d } = row;
  const included = ready(status);
  const [open, setOpen] = useState(false);
  return (
    <div className="automations-recipient">
      <button type="button" aria-expanded={open} onClick={() => setOpen(!open)}>
        <PersonAvatar
          name={person.name}
          code={person.code}
          photo={person.photo}
          className="automations-face"
        />
        <span>
          {person.name}
          <small>{included ? status + ' · ' + destination : status}</small>
        </span>
        {included && (
          <span className={'automations-pill ' + (offline ? 'offline' : 'ok')}>
            {offline ? 'Phone offline' : 'Ready'}
          </span>
        )}
        {open ? <ChevronDown size={16} /> : <ChevronRight size={16} />}
      </button>
      {open && (
        <div className="automations-thread">
          {included ? (
            <>
              <p>From {sender}</p>
              <MessagePreview
                text={person.text}
                slack={status === 'Slack'}
                sender={d.sender.trim()}
              />
            </>
          ) : (
            <div className="automations-body">{person.text}</div>
          )}
        </div>
      )}
    </div>
  );
}

export function RecipientList({
  rows,
  preview,
  expanded,
  show,
}: {
  rows: Rows;
  preview: Preview;
  expanded: boolean;
  show?: () => void;
}) {
  const [open, setOpen] = useState(expanded);
  const [search, setSearch] = useState('');
  const included = rows.filter((r) => ready(r.status));
  const skipped = rows.filter((r) => !ready(r.status));
  const slack = included.filter((r) => r.status === 'Slack').length;
  const offline = included.filter((r) => r.offline).length;
  const matches = (r: Rows[number]) =>
    r.person.name.toLowerCase().includes(search.trim().toLowerCase());
  const matchesReady = included.filter(matches);
  const matchesSkipped = skipped.filter(matches);
  const day =
    fullDay(preview.day) + (preview.day === preview.end ? '' : ' – ' + fullDay(preview.end));
  const counts = [
    slack && slack + ' Slack',
    included.length - slack && included.length - slack + ' SMS',
    offline && offline + ' offline',
    skipped.length && skipped.length + ' skipped',
  ]
    .filter(Boolean)
    .join(' · ');
  return (
    <section className="automations-recipients" aria-label="Recipients">
      <div className="automations-between">
        <button
          type="button"
          className="automations-expand"
          aria-expanded={open}
          onClick={() => setOpen(!open)}
        >
          Recipients <span className="automations-pill blue">{included.length}</span>
          {open ? <ChevronDown size={17} /> : <ChevronRight size={17} />}
        </button>
        {show && (
          <button className="text-button" onClick={show}>
            Review drivers
          </button>
        )}
      </div>
      <div className="automations-between">
        <small>{day}</small>
        <small>{counts}</small>
      </div>
      {open && (
        <>
          <input
            type="search"
            placeholder="Search employees"
            aria-label="Search employees"
            value={search}
            onChange={(e) => setSearch(e.target.value)}
          />
          <div className="automations-roster">
            {!matchesReady.length && !matchesSkipped.length && (
              <p className="muted">No matching employees</p>
            )}
            {matchesReady.map((row) => (
              <Recipient key={row.id} row={row} />
            ))}
            {matchesSkipped.length > 0 && <h3>Skipped · {matchesSkipped.length}</h3>}
            {matchesSkipped.map((row) => (
              <Recipient key={row.id} row={row} />
            ))}
          </div>
        </>
      )}
    </section>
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
