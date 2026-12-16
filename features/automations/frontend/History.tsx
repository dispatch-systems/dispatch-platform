import { useState } from 'react';
import { DataState, Empty } from '../../../core/shell/frontend/ui/index.js';
import { useHistory } from '../api/client.js';
import { amiss, dayName, fullDay, outcomes, went, reasons } from './format.js';

/** An automation's runs, the latest first, and how the one picked went for each person. */
export function History({ id, zone }: { id: string; zone: string }) {
  const { data, error, refresh } = useHistory(id);
  const [issues, setIssues] = useState(false);
  const [picked, setPicked] = useState<string>();
  return (
    <DataState data={data} error={error} retry={refresh}>
      {({ runs }) => {
        const run = runs.find((each) => each.id === picked) ?? runs[0];
        if (!run) return <Empty title="No runs yet" />;
        const summary = (each: (typeof runs)[number]) => ({
          status: each.status,
          reason: each.reason,
          asked: each.texts.filter(
            (text) => text.outcome !== 'no_number' && text.outcome !== 'refused',
          ).length,
          total: each.texts.length,
          delivered: each.texts.filter((t) => t.outcome === 'delivered').length,
          sent: each.texts.filter((t) => t.outcome === 'sent').length,
          failed: each.texts.filter((t) => t.outcome === 'failed').length,
        });
        const attention = run.texts.filter((t) =>
          ['failed', 'refused', 'no_number', 'unknown'].includes(t.outcome),
        );
        return (
          <div className="automations-history">
            <div className="automations-panel automations-runs">
              {runs.map((each) => (
                <button
                  key={each.id}
                  type="button"
                  className={each.id === run.id ? 'on' : ''}
                  onClick={() => {
                    setIssues(false);
                    setPicked(each.id);
                  }}
                >
                  <b>{dayName(each.day, zone)}</b>
                  <span className={`automations-pill ${amiss(summary(each)) ? 'bad' : 'ok'}`}>
                    {went(summary(each))}
                  </span>
                </button>
              ))}
            </div>
            <div className="automations-panel">
              <div className="automations-run-head">
                <div>
                  <h2>{fullDay(run.day)}</h2>
                  {run.manualBy && <span className="muted">Run by {run.manualBy}</span>}
                </div>
                <span className={`automations-pill ${amiss(summary(run)) ? 'bad' : 'ok'}`}>
                  {went(summary(run))}
                </span>
              </div>
              {attention.length > 0 && (
                <button
                  className="text-button automations-issues"
                  onClick={() => setIssues(!issues)}
                >
                  {issues ? 'Show all' : 'Needs attention · ' + attention.length}
                </button>
              )}
              <table className="automations-texts">
                <tbody>
                  {(issues && attention.length ? attention : run.texts).map((text, index) => {
                    const outcome = outcomes[text.outcome];
                    return (
                      <tr key={index}>
                        <th scope="row">
                          {text.name}
                          <div>
                            {text.channel === 'slack'
                              ? 'Slack'
                              : text.channel === 'fallback'
                                ? 'SMS fallback'
                                : 'SMS'}
                          </div>
                        </th>
                        <td>{text.body}</td>
                        <td>
                          <span className={`automations-pill ${outcome.tone}`}>
                            {reasons[text.reason ?? ''] ?? outcome.label}
                          </span>
                        </td>
                      </tr>
                    );
                  })}
                </tbody>
              </table>
            </div>
          </div>
        );
      }}
    </DataState>
  );
}
