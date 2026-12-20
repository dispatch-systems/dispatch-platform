import { useState } from 'react';
import { ChevronDown, Clock3 } from 'lucide-react';
import { DataState, Empty, SearchInput } from '../../../core/shell/frontend/ui/index.js';
import { useHistory } from '../api/client.js';
import type { Run, SentText } from '../api/index.js';
import { amiss, dayName, fullDay, outcomes, went, reasons } from './format.js';

const pending = (text: SentText) => text.outcome === 'waiting' || text.outcome === 'sending';
const sent = (text: SentText) => text.outcome === 'delivered' || text.outcome === 'sent';
const issue = (text: SentText) => !pending(text) && !sent(text);

function summary(run: Run) {
  const total = run.texts.length;
  const active = run.texts.filter(pending).length;
  const counts = {
    status: run.status,
    reason: run.reason,
    asked: run.texts.filter((t) => t.outcome !== 'no_number' && t.outcome !== 'refused').length,
    total,
    delivered: run.texts.filter((t) => t.outcome === 'delivered').length,
    sent: run.texts.filter((t) => t.outcome === 'sent').length,
    failed: run.texts.filter((t) => t.outcome === 'failed').length,
  };
  if (active) return <span className="automations-pill blue">{active} pending</span>;
  return <span className={`automations-pill ${amiss(counts) ? 'bad' : 'ok'}`}>{went(counts)}</span>;
}

function Progress({ run }: { run: Run }) {
  const remaining = run.texts.filter(pending);
  if (!remaining.length) return null;
  const slack = remaining.filter((t) => t.channel === 'slack').length;
  const sms = remaining.length - slack;
  const done = run.texts.filter(sent).length;
  const total = done + remaining.length + run.texts.filter((t) => t.outcome === 'failed').length;
  const eta = run.etaSeconds;
  return (
    <section className="automations-progress" aria-label="Delivery progress">
      <div role="status">
        <strong>
          {done} of {total} sent
        </strong>
        {eta !== null && (
          <span>
            <Clock3 size={15} />
            {eta < 60 ? 'Under a minute left' : `About ${Math.ceil(eta / 60)} min left`}
          </span>
        )}
      </div>
      <progress aria-label="Messages sent" value={done} max={total} />
      <div>
        <span>
          {[sms && sms + ' SMS', slack && slack + ' Slack'].filter(Boolean).join(' · ')} pending
        </span>
        {['waiting_for_phone', 'phone_slowed', 'slack_slowed'].map((reason) => {
          const count = remaining.filter((t) => t.reason === reason).length;
          return (
            count > 0 && (
              <span key={reason} className="automations-pill offline">
                {reasons[reason]} · {count}
              </span>
            )
          );
        })}
      </div>
    </section>
  );
}

function Recipients({ run }: { run: Run }) {
  const [query, setQuery] = useState('');
  const [filter, setFilter] = useState('All');
  const indexed = run.texts.map((text, index) => ({ text, index }));
  const filters = [
    { name: 'All', rows: indexed },
    { name: 'Pending', rows: indexed.filter(({ text }) => pending(text)) },
    { name: 'Sent', rows: indexed.filter(({ text }) => sent(text)) },
    { name: 'Needs attention', rows: indexed.filter(({ text }) => issue(text)) },
  ];
  const matches = filters.find((f) => f.name === filter)?.rows ?? indexed;
  const rows = matches.filter(({ text }) =>
    text.name.toLowerCase().includes(query.trim().toLowerCase()),
  );
  if (!run.texts.length) return null;
  return (
    <>
      <div className="automations-tools">
        <SearchInput
          type="search"
          label="Search employees"
          placeholder="Search employees"
          value={query}
          onChange={setQuery}
        />
        <div className="automations-filters" role="group" aria-label="Delivery status">
          {filters.map(
            ({ name, rows }) =>
              (rows.length > 0 || name === filter) && (
                <button
                  type="button"
                  key={name}
                  onClick={() => setFilter(name)}
                  aria-pressed={filter === name}
                >
                  {name}
                  <span>{rows.length}</span>
                </button>
              ),
          )}
        </div>
      </div>
      {!rows.length && <Empty title="No matching employees" />}
      <div className="automations-history-rows">
        {rows.map(({ text, index }) => {
          const outcome = outcomes[text.outcome];
          return (
            <details key={index}>
              <summary>
                <strong>{text.name}</strong>
                <span className="muted">
                  {text.channel === 'slack'
                    ? 'Slack'
                    : text.channel === 'fallback'
                      ? 'SMS fallback'
                      : 'SMS'}
                </span>
                <span className={`automations-pill ${outcome.tone}`}>
                  {reasons[text.reason ?? ''] ?? outcome.label}
                </span>
                <ChevronDown size={15} />
              </summary>
              <div>{text.body}</div>
            </details>
          );
        })}
      </div>
    </>
  );
}

/** An automation's runs, the latest first, and how the one picked went for each person. */
export function History({ id, zone }: { id: string; zone: string }) {
  const { data, error, refresh } = useHistory(id);
  const [picked, setPicked] = useState<string>();
  return (
    <DataState data={data} error={error} retry={refresh}>
      {({ runs }) => {
        const run = runs.find((each) => each.id === picked) ?? runs[0];
        if (!run) return <Empty title="No runs yet" />;
        return (
          <div className="automations-history">
            <div className="automations-panel automations-runs">
              {runs.map((each) => (
                <button
                  key={each.id}
                  type="button"
                  className={each.id === run.id ? 'on' : ''}
                  aria-pressed={each.id === run.id}
                  onClick={() => setPicked(each.id)}
                >
                  <b>{dayName(each.day, zone)}</b>
                  {summary(each)}
                </button>
              ))}
            </div>
            <div className="automations-panel">
              <div className="automations-run-head">
                <div>
                  <h2>{fullDay(run.day)}</h2>
                  {run.manualBy && <span className="muted">Run by {run.manualBy}</span>}
                </div>
                {!run.texts.some(pending) && summary(run)}
              </div>
              <Progress run={run} />
              <Recipients key={run.id} run={run} />
            </div>
          </div>
        );
      }}
    </DataState>
  );
}
