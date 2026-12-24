import { Fragment, type ReactNode } from 'react';
import {
  ArrowRight,
  Check,
  ChevronDown,
  Eye,
  RotateCw,
  Settings,
  TriangleAlert,
} from 'lucide-react';
import { timeOfDay } from '../../../shell/frontend/lib/format.js';
import type { AuditChange, AuditEvent } from '../../api/index.js';
import { areas } from './areas.js';
import { exactTime } from './times.js';
import type { Subject } from './useAuditFilters.js';
import {
  changeValue,
  edits,
  failure,
  fieldLabel,
  notes,
  quiet,
  sentence,
  support,
  unsaidDetail,
  views,
} from './wording.js';

/** One line of the feed: an event, or a run of visits by one person, newest first. */
export type Entry = { key: string; events: AuditEvent[] };

function Change({ change }: { change: AuditChange }) {
  const value = (side: string) => changeValue(change.field, side);
  if (change.field === 'permission')
    return change.to === null ? (
      <span className="audit-pill removed">− {value(change.from!)}</span>
    ) : (
      <span className="audit-pill added">+ {value(change.to)}</span>
    );
  return (
    <span className="audit-change">
      {change.field !== 'role' && <span>{fieldLabel(change.field)}</span>}
      {change.from !== null && <span className="audit-pill old">{value(change.from)}</span>}
      {change.from !== null && change.to !== null && <ArrowRight size={12} aria-hidden />}
      {change.to !== null && <span className="audit-pill">{value(change.to)}</span>}
    </span>
  );
}

/** What an event's second line shows, read left to right: why it failed, who asked, what changed. */
function secondLine(event: AuditEvent): ReactNode[] {
  const reason = failure(event);
  const failed = event.action.endsWith('.failed') && reason;
  const detail = unsaidDetail(event);
  const changes = edits(event);
  const granted = changes.filter((change) => change.field === 'permission');
  return [
    failed ? <span className="audit-failure">{failed}</span> : reason,
    ...notes(event, true),
    detail && <span className="audit-pill">{detail}</span>,
    ...changes
      .filter((change) => change.field !== 'permission')
      .map((change, index) => <Change key={index} change={change} />),
    granted.length > 0 && (
      <span className="audit-change">
        {granted.map((change, index) => (
          <Change key={index} change={change} />
        ))}
      </span>
    ),
  ].filter(Boolean);
}

/** An entry's line in the feed, and its detail while it is open. */
export function AuditEntry({
  entry,
  timeZone,
  expanded,
  onToggle,
  onInvolving,
}: {
  entry: Entry;
  timeZone: string;
  expanded: boolean;
  onToggle: () => void;
  onInvolving: (subject: Subject) => void;
}) {
  const event = entry.events[0]!;
  const run = entry.events.length > 1;
  const clock = (at: string) => timeOfDay(at, timeZone);
  const failed = event.action.endsWith('.failed') && failure(event);
  const retrying = event.action === 'collection.retrying';
  const Icon = retrying
    ? RotateCw
    : failed
      ? TriangleAlert
      : event.action === 'collection.completed'
        ? Check
        : views.has(event.action)
          ? Eye
          : (areas.find(([id]) => id === event.area)?.[2] ?? Settings);
  const text = run ? [...sentence(event), ` ${entry.events.length} times`] : sentence(event);
  const second = run ? notes(event, true) : secondLine(event);
  return (
    <li className={quiet(event) || retrying ? 'quiet' : undefined}>
      <button className="audit-row" aria-expanded={expanded} onClick={onToggle}>
        <span
          className={`audit-icon${retrying ? '' : failed ? ' failed' : event.action === 'collection.completed' ? ' done' : ''}${support(event) ? ' support' : ''}`}
        >
          <Icon size={16} aria-hidden />
        </span>
        <span className="audit-body">
          <span>
            {text.map((part, index) =>
              typeof part === 'string' ? (
                <Fragment key={index}>{part}</Fragment>
              ) : (
                <strong key={index}>{part.strong}</strong>
              ),
            )}
          </span>
          {second.length > 0 && (
            <span className="audit-sub">
              {second.map((part, index) => (
                <Fragment key={index}>
                  {index > 0 && <span aria-hidden>·</span>}
                  {typeof part === 'string' ? <span>{part}</span> : part}
                </Fragment>
              ))}
            </span>
          )}
        </span>
        <time dateTime={event.at}>
          {run ? `${clock(entry.events.at(-1)!.at)} – ${clock(event.at)}` : clock(event.at)}
          {run && <ChevronDown size={16} className="audit-chevron" aria-hidden />}
        </time>
      </button>
      {expanded && <EntryDetail entry={entry} timeZone={timeZone} onInvolving={onInvolving} />}
    </li>
  );
}

function EntryDetail({
  entry,
  timeZone,
  onInvolving,
}: {
  entry: Entry;
  timeZone: string;
  onInvolving: (subject: Subject) => void;
}) {
  const event = entry.events[0]!;
  const run = entry.events.length > 1;
  return (
    <dl className="audit-detail">
      {run ? (
        <Row label="Times">
          {entry.events.map((visit) => timeOfDay(visit.at, timeZone)).join(', ')}
        </Row>
      ) : (
        <Row label="Exact time">{exactTime(event.at, timeZone)}</Row>
      )}
      <Row label="By">{event.actorName}</Row>
      {event.dspName && <Row label="DSP">{event.dspName}</Row>}
      {event.target && <Row label="Subject">{event.target}</Row>}
      {!run && event.detail && <Row label="Detail">{event.detail}</Row>}
      <Row label="Event">
        <code>
          {event.action} · #{event.id}
        </code>
      </Row>
      {!run && (event.target || event.ref) && (
        <div className="audit-links">
          {event.target && event.ref?.kind !== 'job' && (
            <button
              className="text-button"
              onClick={() =>
                onInvolving({
                  key: event.ref ? `${event.ref.kind}:${event.ref.id}` : '',
                  name: event.target!,
                })
              }
            >
              All activity involving {event.target}
            </button>
          )}
        </div>
      )}
    </dl>
  );
}

function Row({ label, children }: { label: string; children: ReactNode }) {
  return (
    <div>
      <dt>{label}</dt>
      <dd>{children}</dd>
    </div>
  );
}
