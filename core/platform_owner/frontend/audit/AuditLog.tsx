import { useState } from 'react';
import { Calendar, ChevronDown, Download, X } from 'lucide-react';
import { localDate } from '../../../shell/frontend/lib/day.js';
import type { AuditEvent } from '../../api/index.js';
import { useAuditPage, exportAudit } from '../../api/client.js';
import { DataState, Empty, ErrorBox, SearchInput } from '../../../shell/frontend/ui/index.js';
import { downloadCsv } from '../../../shell/frontend/lib/csv.js';
import { deviceTimezone } from '../../../shell/frontend/lib/format.js';
import { useAction } from '../../../shell/frontend/runtime/useAction.js';
import { areas } from './areas.js';
import { AuditEntry, type Entry } from './AuditEntry.js';
import { exportHeader, exportRow } from './export.js';
import { dayLabel } from './times.js';
import { useAuditFilters, type Subject } from './useAuditFilters.js';
import { views } from './wording.js';
import './audit.css';

const ranges: [string, string][] = [
  ['7', 'Last 7 days'],
  ['30', 'Last 30 days'],
  ['90', 'Last 90 days'],
  ['all', 'All time'],
];
// Repeated visits by one person collapse into a single quiet line.
function entries(events: AuditEvent[]): Entry[] {
  const out: Entry[] = [];
  for (const event of events) {
    const last = out.at(-1)?.events[0];
    if (
      last &&
      views.has(event.action) &&
      last.action === event.action &&
      last.actorName === event.actorName &&
      last.dspId === event.dspId &&
      last.detail === event.detail
    )
      out.at(-1)!.events.push(event);
    else out.push({ key: String(event.id), events: [event] });
  }
  return out;
}

export function AuditLog() {
  const timeZone = deviceTimezone();
  const filters = useAuditFilters();
  const { area, setArea, actor, setActor, range, setRange, search, setSearch } = filters;
  const { within, setWithin, subject, setSubject, query } = filters;
  const [open, setOpen] = useState<Set<string>>(new Set());
  const [truncated, setTruncated] = useState('');
  const { data, stale, error, refresh, paused } = useAuditPage(query, filters.limit);
  const page = data ?? stale;
  const pending = filters.typing || !data;
  const busy = pending && !paused && !error;

  // Runs of visits are found within a day, so none spans two.
  const days: { label: string; events: AuditEvent[] }[] = [];
  for (const event of page?.events ?? []) {
    const label = dayLabel(event.at, timeZone);
    if (days.at(-1)?.label === label) days.at(-1)!.events.push(event);
    else days.push({ label, events: [event] });
  }

  const toggle = (key: string) =>
    setOpen((current) => {
      const next = new Set(current);
      if (!next.delete(key)) next.add(key);
      return next;
    });
  const involve = (next: Subject) => {
    setSubject(next);
    window.scrollTo({ top: 0 });
  };
  const download = useAction(
    async () => {
      setTruncated('');
      // The server records the export and returns every matching event.
      const all = await exportAudit(query);
      if (all.total > all.events.length)
        setTruncated(
          `Exported the newest ${all.events.length.toLocaleString('en-US')} of ${all.total.toLocaleString('en-US')} events.`,
        );
      const rows = all.events.map((event) => exportRow(event, timeZone));
      downloadCsv(`audit-log-${localDate(timeZone)}.csv`, exportHeader, rows);
    },
    { inline: true },
  );

  const counts = page?.counts ?? {};
  const everything = areas.reduce((sum, [id]) => sum + (counts[id] ?? 0), 0);
  return (
    <div className="audit-log" aria-busy={busy && Boolean(page)}>
      <ErrorBox message={error || download.error || truncated} />
      <div className="audit-toolbar">
        <SearchInput
          type="search"
          label="Search activity"
          placeholder="Search people, roles, schedules…"
          value={search}
          onChange={setSearch}
        />
        <label className="audit-select">
          <span>DSP</span>
          <select aria-label="DSP" value={within} onChange={(e) => setWithin(e.target.value)}>
            <option value="">All DSPs</option>
            {page?.dsps.map((dsp) => (
              <option key={dsp.id} value={dsp.id}>
                {dsp.name}
              </option>
            ))}
          </select>
          <ChevronDown size={16} aria-hidden />
        </label>
        <label className="audit-select">
          <span>Person</span>
          <select aria-label="Person" value={actor} onChange={(e) => setActor(e.target.value)}>
            <option value="">Everyone</option>
            {page?.actors.map((person) => (
              <option key={person.id} value={person.id}>
                {person.name}
              </option>
            ))}
          </select>
          <ChevronDown size={16} aria-hidden />
        </label>
        <label className="audit-select">
          <Calendar size={16} aria-hidden />
          <select aria-label="Date range" value={range} onChange={(e) => setRange(e.target.value)}>
            {ranges.map(([value, label]) => (
              <option key={value} value={value}>
                {label}
              </option>
            ))}
          </select>
          <ChevronDown size={16} aria-hidden />
        </label>
        <button
          onClick={() => void download.run()}
          disabled={download.busy || pending || paused || !data?.total}
        >
          <Download size={16} />
          Export
        </button>
      </div>
      <div className="audit-chips" role="group" aria-label="Area">
        <button className="audit-chip" aria-pressed={!area} onClick={() => setArea('')}>
          All <i>{everything}</i>
        </button>
        {areas
          .filter(([id]) => counts[id] || area === id)
          .map(([id, label]) => (
            <button
              key={id}
              className="audit-chip"
              aria-pressed={area === id}
              onClick={() => setArea(id)}
            >
              {label} <i>{counts[id] ?? 0}</i>
            </button>
          ))}
        {(Boolean(counts.failures) || area === 'failures') && (
          <button
            className="audit-chip failures"
            aria-pressed={area === 'failures'}
            onClick={() => setArea('failures')}
          >
            Failures <i>{counts.failures ?? 0}</i>
          </button>
        )}
        {subject && (
          <button
            className="audit-chip subject"
            aria-label={`Stop showing only ${subject.name}`}
            onClick={() => setSubject(null)}
          >
            Involving {subject.name} <X size={13} aria-hidden />
          </button>
        )}
      </div>
      {paused && pending && page && (
        <p className="notice" role="status">
          Activity loading is paused. It will resume when this page is visible and you’re online.
        </p>
      )}
      <DataState data={page} failed={Boolean(error)} retry={refresh}>
        {(page) =>
          !page.events.length ? (
            <Empty title={filters.filtered ? 'No matching activity' : 'No activity yet'} />
          ) : (
            <div className="audit-results" aria-busy={busy} inert={pending}>
              {days.map((group) => (
                <section key={group.label} aria-label={group.label}>
                  <h2 className="audit-day">{group.label}</h2>
                  <ol className="audit-feed">
                    {entries(group.events).map((entry) => (
                      <AuditEntry
                        key={entry.key}
                        entry={entry}
                        timeZone={timeZone}
                        expanded={open.has(entry.key)}
                        onToggle={() => toggle(entry.key)}
                        onInvolving={involve}
                      />
                    ))}
                  </ol>
                </section>
              ))}
              <p className="audit-more">
                Showing {page.events.length} of {page.total}
                {page.events.length < page.total && filters.canLoadMore && (
                  <button onClick={filters.loadMore}>Load more</button>
                )}
              </p>
            </div>
          )
        }
      </DataState>
    </div>
  );
}
