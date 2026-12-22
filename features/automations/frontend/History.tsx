import { useState } from 'react';
import { ChevronDown, Clock3 } from 'lucide-react';
import { DataState, Empty, SearchInput } from '../../../core/shell/frontend/ui/index.js';
import { useHistory, useRun } from '../api/client.js';
import type { Run, RunDetails, SentText } from '../api/index.js';
import { amiss, dayName, fullDay, outcomes, went, reasons } from './format.js';

const pending = (text: SentText) => text.outcome === 'waiting' || text.outcome === 'sending';
const sent = (text: SentText) => text.outcome === 'delivered' || text.outcome === 'sent';
const issue = (text: SentText) => !pending(text) && !sent(text);

function summary(run: Run) {
  if (run.pending) return <span className="automations-pill blue">{run.pending} pending</span>;
  return <span className={`automations-pill ${amiss(run) ? 'bad' : 'ok'}`}>{went(run)}</span>;
}

function Progress({ details: { run, texts, etaSeconds: eta } }: { details: RunDetails }) {
  const remaining = texts.filter(pending);
  if (!remaining.length) return null;
  const slack = remaining.filter((t) => t.channel === 'slack').length;
  const sms = remaining.length - slack;
  const done = run.delivered + run.sent;
  const total = done + remaining.length + run.failed;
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

function Recipients({ texts }: { texts: SentText[] }) {
  const [query, setQuery] = useState('');
  const [filter, setFilter] = useState('All');
  const indexed = texts.map((text, index) => ({ text, index }));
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
  if (!texts.length) return null;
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
  const listed = data?.runs.find((each) => each.id === picked) ?? data?.runs[0];
  const details = useRun(id, listed?.id);
  // The run open is read more often than the list, which shows it as it was read there.
  const run = details.data?.run ?? listed;
  return (
    <DataState data={data} error={error} retry={refresh}>
      {({ runs }) => {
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
                  {summary(each.id === run.id ? run : each)}
                </button>
              ))}
            </div>
            <div className="automations-panel">
              <div className="automations-run-head">
                <div>
                  <h2>{fullDay(run.day)}</h2>
                  {run.manualBy && <span className="muted">Run by {run.manualBy}</span>}
                </div>
                {!run.pending && summary(run)}
              </div>
              <DataState data={details.data} error={details.error} retry={details.refresh}>
                {(each) => (
                  <>
                    <Progress details={each} />
                    <Recipients key={run.id} texts={each.texts} />
                  </>
                )}
              </DataState>
            </div>
          </div>
        );
      }}
    </DataState>
  );
}
