import { useState } from 'react';
import { ChevronRight } from 'lucide-react';
import { phoneText } from '../../../core/shell/frontend/lib/format.js';
import { PersonAvatar } from '../../../core/shell/frontend/runtime/PersonAvatar.js';
import { Modal, SaveChangesDialog, SearchInput } from '../../../core/shell/frontend/ui/index.js';
import type {
  AutomationsOverview,
  Destination,
  Options,
  Preview,
  PreviewPerson,
} from '../api/index.js';
import { reasons } from './format.js';
import { Delivery, ready, result } from './Delivery.js';
import { Roster, MessagePreview } from './Roster.js';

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
    const channel: 'slack' | 'fallback' | 'sms' = slack
      ? 'slack'
      : status === 'SMS fallback'
        ? 'fallback'
        : 'sms';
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
      channel,
      source: slack ? team?.name : phone?.number,
      mayTest: slack ? overview.mayChat : phone?.mayText,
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

export function RecipientList({
  rows,
  preview,
  expanded,
  inspect,
  show,
}: {
  rows: Rows;
  preview: Preview;
  expanded: boolean;
  inspect?: (code: string) => void;
  show?: () => void;
}) {
  const people = rows.map(({ person, status, sender, destination, offline, channel }) => ({
    code: person.code,
    name: person.name,
    body: person.text,
    channel,
    sender: sender ?? '',
    destination: destination ?? '',
    offline,
    skipped: ready(status) ? null : status,
  }));
  return (
    <Roster
      inspect={inspect}
      people={people}
      day={preview.day}
      end={preview.end}
      expanded={expanded}
      show={show}
    />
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
  const [editing, setEditing] = useState<{ code: string; draft: Destination; confirm?: boolean }>();
  const selected = rows.find((r) => editing && r.person.code === editing.code);
  function dismiss() {
    if (editing && JSON.stringify(editing.draft) !== JSON.stringify(selected?.d)) {
      setEditing({ ...editing, confirm: true });
    } else {
      setEditing(undefined);
    }
  }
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
        <SearchInput
          type="search"
          label="Find driver"
          placeholder="Find driver"
          value={search}
          onChange={setSearch}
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
                {reasons[status] ?? status}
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
        <Modal title={selected.person.name} onClose={dismiss}>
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
      {editing?.confirm && (
        <SaveChangesDialog
          saveable
          discard={() => setEditing(undefined)}
          save={() => {
            apply(editing.code, editing.draft);
            return Promise.resolve(true);
          }}
          stay={() => setEditing({ ...editing, confirm: false })}
        />
      )}
    </>
  );
}
