import { useState } from 'react';
import { ChevronRight } from 'lucide-react';
import { PersonAvatar } from '../../../core/shell/frontend/runtime/PersonAvatar.js';
import { useSaveChanges } from '../../../core/shell/frontend/runtime/useSaveChanges.js';
import { Modal, SearchInput } from '../../../core/shell/frontend/ui/index.js';
import type { AutomationsOverview, Destination, Options, Preview } from '../api/index.js';
import { reachText } from './format.js';
import { Delivery } from './Delivery.js';
import type { Rows } from './recipients.js';
import { Roster, MessagePreview } from './Roster.js';

/** The schedule as read for the draft, and whom it reaches. */
export interface Reading {
  preview?: Preview;
  error: string;
  retry: () => void;
  rows: Rows;
}

export function ScheduleState({
  preview,
  error,
  retry,
}: Pick<Reading, 'preview' | 'error' | 'retry'>) {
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

/** The message to a made-up person, while there is nobody to show it to. */
export function Example({
  options,
  reading: { preview, rows },
}: {
  options: Options;
  reading: Reading;
}) {
  if (!preview || (!preview.incomplete && rows.length)) return null;
  return (
    <div className="automations-thread">
      <p>Example</p>
      <MessagePreview
        text={preview.example}
        slack={options.delivery.method !== 'sms'}
        sender={options.delivery.sender}
      />
    </div>
  );
}

/** Whom the draft reaches, or why that can't be shown. */
export function RecipientList({
  reading,
  expanded = false,
  inspect,
  show,
}: {
  reading: Reading;
  expanded?: boolean;
  /** Opens someone's own test, where one can be sent now. */
  inspect?: (code: string) => void;
  show?: () => void;
}) {
  const { preview, rows } = reading;
  const people = rows.map(({ person, channel, skipped, sender, destination, offline }) => ({
    code: person.code,
    name: person.name,
    body: person.text,
    // A skipped message reads as a text.
    channel: channel ?? 'sms',
    sender: sender ?? '',
    destination: destination ?? '',
    offline,
    skipped,
  }));
  return (
    <>
      <ScheduleState {...reading} />
      {preview?.read && !preview.incomplete && people.length > 0 && (
        <Roster
          inspect={preview.canTest ? inspect : undefined}
          people={people}
          day={preview.day}
          end={preview.end}
          expanded={expanded}
          show={show}
        />
      )}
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
  const { leave, asking } = useSaveChanges({
    dirty: editing !== undefined && JSON.stringify(editing.draft) !== JSON.stringify(selected?.d),
    saveable: true,
    save: () => {
      apply(editing!.code, editing!.draft);
      return Promise.resolve(true);
    },
  });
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
          {visible.map(({ person, id, custom, offline, d, ...reached }) => (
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
              <small className={offline || reached.skipped ? 'amiss' : ''}>
                {reachText(reached)}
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
        <Modal title={selected.person.name} onClose={() => leave(() => setEditing(undefined))}>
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
      {asking}
    </>
  );
}
