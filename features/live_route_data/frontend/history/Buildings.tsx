import { useState } from 'react';
import { Search, X } from 'lucide-react';
import { usePlaces } from '../../api/client.js';
import type { Place } from '../../api/history.js';
import { sampleId } from './demo.js';
import { at, codes, date, labels, states } from './model.js';
import { status } from './paint.js';
import type { Building } from './survey.js';

export type Location = Place & { number?: string };
export function SearchBox({ fixture, go }: { fixture: boolean; go: (place: Location) => void }) {
  const [text, write] = useState('');
  const [query, submit] = useState('');
  const [, number, street, near] =
    /^(?:(\d{1,9}(?:[-/][a-zA-Z0-9]+|[a-zA-Z])?)\s+)?([^,]+)(?:,\s*(.*))?$/.exec(query) ?? [];
  const find = street?.trim() ?? '';
  const valid = find.length >= 2;
  const lookup = new URLSearchParams({ find });
  if (number) lookup.set('number', String(parseInt(number, 10)));
  if (near) lookup.set('near', near);
  const result = usePlaces(valid && !fixture ? lookup.toString() : '');
  const places = fixture
    ? codes
        .map((k) => ({ name: k === 'CA' ? 'Ventura, CA 93001' : states[k]![0], id: sampleId(k) }))
        .filter((a) => a.name.toLowerCase().includes(find.toLowerCase()))
    : result.data;
  return (
    <form
      className="md-search"
      onSubmit={(e) => {
        e.preventDefault();
        submit(text.trim());
      }}
      onKeyDown={(e) => {
        if (e.key === 'Escape') submit('');
      }}
    >
      <input
        type="search"
        aria-label="Address, city or ZIP"
        placeholder="Address, city or ZIP"
        value={text}
        maxLength={80}
        onChange={(e) => {
          write(e.target.value);
          submit('');
        }}
      />
      <button aria-label="Search map">
        <Search size={16} />
      </button>
      {query && (
        <div className="md-results">
          <div className="md-line">
            <b>
              {!valid
                ? 'Enter a street, city or ZIP'
                : result.error
                  ? 'Search unavailable'
                  : result.loading
                    ? 'Searching…'
                    : places?.length
                      ? 'Measured areas'
                      : 'No matching areas'}
            </b>
            <button type="button" aria-label="Close search" onClick={() => submit('')}>
              <X size={15} />
            </button>
          </div>
          {valid &&
            places?.slice(0, 12).map((p, i) => (
              <button
                type="button"
                key={i}
                onClick={() => {
                  go({ ...p, number });
                  submit('');
                  write('');
                }}
              >
                {p.name}
              </button>
            ))}
        </div>
      )}
    </form>
  );
}
export function BuildingCard({
  building,
  before,
  after,
  close,
}: {
  building: Building;
  before: string;
  after: string;
  close: () => void;
}) {
  const { prior, today, delta, roof } = building;
  const last = at(roof, after);
  const [more, toggle] = useState(false);
  return (
    <section className="md-card">
      <div className="md-line">
        <strong className="md-address">
          {today?.[2] || prior?.[2] || (today?.[1] ? 'Number ' + today[1] : 'Building')}
        </strong>
        <button aria-label="Close building" onClick={close}>
          <X size={17} />
        </button>
      </div>
      <div className="md-line">
        <span>
          {today ? labels[today[0]] : 'Not measured'}
          {today?.[4] && today[0] !== 'direct' ? ' · Number only' : ''}
        </span>
        <b className="md-chip">{delta}</b>
      </div>
      {before !== after && (
        <small>
          {date(before)} · {status(prior)} → {date(after)} · {status(today)}
        </small>
      )}
      <div className="md-line">
        <small>{today?.[3] ?? prior?.[3]}</small>
        <button className="md-link" onClick={() => toggle(!more)} aria-expanded={more}>
          History
        </button>
      </div>
      {more && (
        <dl className="md-rows">
          {roof[3]
            .filter((e) => e[0] <= after)
            .reverse()
            .map((e) => (
              <div key={e[0]}>
                <dt>{e[0]}</dt>
                <dd>{e[1]?.[2] || status(e[1])}</dd>
              </div>
            ))}
          {!last && <div>Not measured</div>}
        </dl>
      )}
    </section>
  );
}
export function BuildingList({
  items,
  choose,
  close,
}: {
  items: Building[];
  choose: (item: Building) => void;
  close: () => void;
}) {
  const [offset, page] = useState(0);
  const [filter, show] = useState('All');
  const rows = items.filter(
    (b) =>
      filter === 'All' ||
      (filter === 'Changed' ? b.delta !== 'Unchanged' : status(b.today) === filter),
  );
  const start = offset >= rows.length ? 0 : offset;
  return (
    <section className="md-card md-list">
      <div className="md-line">
        <strong>In view · {rows.length.toLocaleString('en-US')}</strong>
        <button aria-label="Close list" onClick={close}>
          <X size={17} />
        </button>
      </div>
      <select
        aria-label="Filter buildings"
        value={filter}
        onChange={(e) => {
          page(0);
          show(e.target.value);
        }}
      >
        {['All', 'Copyable', 'Number only', 'Neither', 'Changed'].map((k) => (
          <option key={k}>{k}</option>
        ))}
      </select>
      {rows.slice(start, start + 20).map((b, i) => (
        <button key={i} className="md-item" onClick={() => choose(b)}>
          {b.today?.[2] ||
            b.prior?.[2] ||
            (b.today?.[1] ? 'Number ' + b.today[1] : 'Building ' + (start + i + 1))}
          <small>{status(b.today)}</small>
        </button>
      ))}
      {rows.length > 20 && (
        <div className="md-line">
          <button disabled={!start} onClick={() => page(start - 20)}>
            Previous
          </button>
          <button disabled={rows.length <= start + 20} onClick={() => page(start + 20)}>
            Next
          </button>
        </div>
      )}
    </section>
  );
}
