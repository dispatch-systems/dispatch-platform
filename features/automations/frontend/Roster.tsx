import { use, useState } from 'react';
import { createPortal } from 'react-dom';
import { ArrowDownAZ, ChevronDown, ChevronRight, ExternalLink } from 'lucide-react';
import { OpenPage } from '../../../core/shell/frontend/runtime/PageTabs.js';
import { pageHash } from '../../../core/shell/frontend/runtime/navigation.js';
import { Modal, SearchInput } from '../../../core/shell/frontend/ui/index.js';
import type { RunRecipient } from '../api/index.js';
import { fullDay, reasons } from './format.js';

interface Selection {
  codes: ReadonlySet<string>;
  change: (codes: Set<string>) => void;
  busy: boolean;
}

interface Props {
  people: RunRecipient[];
  day: string;
  end: string;
  expanded?: boolean;
  show?: () => void;
  selection?: Selection;
  inspect?: (code: string) => void;
}

const alphabetical = new Intl.Collator('en', { sensitivity: 'base', numeric: true });
const filters = ['All', 'Slack', 'SMS', 'Offline', 'Skipped'] as const;
type Filter = (typeof filters)[number];

function matches(person: RunRecipient, filter: Filter) {
  if (filter === 'All') return true;
  if (filter === 'Skipped') return !!person.skipped;
  if (person.skipped) return false;
  if (filter === 'Offline') return person.offline;
  return filter === 'Slack' ? person.channel === 'slack' : person.channel !== 'slack';
}

function label(person: RunRecipient) {
  if (person.skipped === 'offboarded_number') return 'Profile conflict';
  if (person.skipped === 'number_changed') return 'Check number';
  if (person.skipped) return reasons[person.skipped] ?? person.skipped;
  if (person.offline) return 'SMS offline';
  if (person.channel === 'fallback') return 'SMS fallback';
  return person.channel === 'slack' ? 'Slack' : 'SMS';
}

function sortedName(name: string, last: boolean) {
  if (!last) return name;
  const split = name.lastIndexOf(' ');
  return split < 0 ? name : name.slice(split + 1) + ', ' + name.slice(0, split);
}

function parts(body: string) {
  const count = Array.from(body).length;
  const ascii = Array.from(body).every((c) => c.charCodeAt(0) < 128);
  return count <= (ascii ? 160 : 70) ? 1 : Math.ceil(count / (ascii ? 153 : 67));
}

export function MessagePreview({
  text,
  slack,
  sender,
}: {
  text: string;
  slack: boolean;
  sender: string;
}) {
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

function Details({ person, close }: { person: RunRecipient; close: () => void }) {
  const { skipped, channel, sender, destination, offline, code } = person;
  const page = use(OpenPage);
  const review =
    page && code && (skipped === 'offboarded_number' || skipped === 'shared_number')
      ? pageHash(page, 'driver-match', { phone: code })
      : undefined;
  const method = channel === 'slack' ? 'Slack DM' : channel === 'fallback' ? 'SMS fallback' : 'SMS';
  return createPortal(
    <Modal above title={person.name} onClose={close}>
      <div className="automations-detail">
        {skipped ? (
          <div className="automations-between">
            <span className="automations-warning">Skipped · {reasons[skipped] ?? skipped}</span>
            {review && (
              <a
                className="automations-match"
                href={review}
                target="_blank"
                rel="noopener"
                onClick={close}
              >
                Review in Driver Match <ExternalLink size={14} aria-hidden="true" />
              </a>
            )}
          </div>
        ) : (
          <>
            {offline && <div className="automations-warning">Sending phone offline</div>}
            <dl>
              <dt>From</dt>
              <dd>{sender}</dd>
              <dt>To</dt>
              <dd>
                {method} · {destination}
              </dd>
            </dl>
          </>
        )}
        {person.body && (
          <div className="automations-thread">
            <MessagePreview text={person.body} slack={channel === 'slack'} sender={sender} />
          </div>
        )}
      </div>
    </Modal>,
    document.body,
  );
}

/** Filtering affects only the rows in view. A manual selection belongs to the whole run. */
export function Roster({ people, day, end, expanded = true, show, selection, inspect }: Props) {
  const [open, setOpen] = useState(expanded);
  const [query, setQuery] = useState('');
  const [filter, setFilter] = useState<Filter>('All');
  const [last, setLast] = useState(false);
  const [picked, setPicked] = useState<string>();
  const counts = filters.map((key) => ({
    key,
    count: people.filter((p) => matches(p, key)).length,
  }));
  const eligible = people.filter((p) => !p.skipped).length;
  const term = query.trim().toLowerCase();
  const rows = people.map((person, index) => ({
    person,
    key: person.code ?? 'unmatched-' + index,
    name: sortedName(person.name, last),
  }));
  const current = rows.find((row) => row.key === picked);
  const visible = rows
    .filter(
      ({ person, name }) =>
        matches(person, filter) &&
        (person.name.toLowerCase().includes(term) || name.toLowerCase().includes(term)),
    )
    .sort((a, b) => alphabetical.compare(a.name, b.name));
  const codes = visible.flatMap(({ person }) =>
    person.code && !person.skipped ? [person.code] : [],
  );
  const checked = selection && codes.every((code) => selection.codes.has(code));
  const narrowed = filter !== 'All' || !!term;
  function toggle(keys: string[], include: boolean) {
    if (!selection || selection.busy) return;
    const next = new Set(selection.codes);
    for (const key of keys) {
      if (include) next.add(key);
      else next.delete(key);
    }
    selection.change(next);
  }
  const title = (
    <>
      Recipients{' '}
      <span className="automations-pill blue">
        {eligible} of {people.length} {selection ? 'eligible' : 'included'}
      </span>
    </>
  );
  return (
    <section className="automations-recipients" aria-label="Recipients">
      <div className="automations-between">
        {selection ? (
          <h2>{title}</h2>
        ) : (
          <button
            type="button"
            className="automations-expand"
            aria-expanded={open}
            onClick={() => setOpen(!open)}
          >
            {title}
            {open ? <ChevronDown size={17} /> : <ChevronRight size={17} />}
          </button>
        )}
        {show && (
          <button className="text-button" onClick={show}>
            Review drivers
          </button>
        )}
      </div>
      <small>
        {fullDay(day)}
        {day !== end && ' – ' + fullDay(end)}
      </small>
      {open && (
        <>
          <div className="automations-tools">
            <SearchInput
              type="search"
              label="Search employees"
              placeholder="Search employees"
              value={query}
              onChange={setQuery}
            />
            <button type="button" onClick={() => setLast(!last)}>
              <ArrowDownAZ size={16} />
              {last ? 'Last name' : 'First name'}
            </button>
            <div className="automations-filters" role="group" aria-label="Filter recipients">
              {counts.map(({ key, count }) => (
                <button
                  type="button"
                  key={key}
                  className={
                    count && (key === 'Skipped' || key === 'Offline')
                      ? key.toLowerCase()
                      : undefined
                  }
                  aria-pressed={filter === key}
                  onClick={() => setFilter(key)}
                >
                  {key}
                  <span>{count}</span>
                </button>
              ))}
            </div>
          </div>
          {selection && (
            <div className="automations-between">
              <strong aria-live="polite">
                {selection.codes.size} of {eligible} selected
              </strong>
              {!!codes.length && (
                <button
                  className="text-button"
                  disabled={selection.busy}
                  onClick={() => toggle(codes, !checked)}
                >
                  {checked ? 'Clear' : 'Select'} {narrowed ? 'visible' : 'all'}
                </button>
              )}
            </div>
          )}
          <div className="automations-roster-scroll" key={filter + term + last}>
            {visible.length === 0 && <p className="muted">No matching employees</p>}
            <div className="automations-roster">
              {visible.map(({ person, key, name }) => {
                const { code, skipped, offline } = person;
                return (
                  <div key={key} className="automations-recipient">
                    {selection && code && !skipped && (
                      <input
                        type="checkbox"
                        aria-label={person.name}
                        disabled={selection.busy}
                        checked={selection.codes.has(code)}
                        onChange={(e) => toggle([code], e.target.checked)}
                      />
                    )}
                    <button
                      type="button"
                      aria-haspopup="dialog"
                      onClick={() => (inspect && code && !skipped ? inspect(code) : setPicked(key))}
                      title={person.name}
                    >
                      <span>{name}</span>
                      <small className={skipped ? 'skipped' : offline ? 'offline' : ''}>
                        {label(person)}
                      </small>
                    </button>
                  </div>
                );
              })}
            </div>
          </div>
          {current && <Details person={current.person} close={() => setPicked(undefined)} />}
        </>
      )}
    </section>
  );
}
