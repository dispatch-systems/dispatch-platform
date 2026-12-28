import { useMemo, useState } from 'react';
import { RefreshCw } from 'lucide-react';
import { Header, Tabs, DataState, Empty } from '../../../../core/shell/frontend/ui/index.js';
import {
  replaceHashQuery,
  useHashQuery,
} from '../../../../core/shell/frontend/runtime/navigation.js';
import { useSurvey } from '../../api/client.js';
import type { Survey } from '../../api/history.js';
import { states, codes, tabs, type Period } from './model.js';
import { Dates } from './common.js';
import { Atlas } from './Atlas.js';
import { Buildings } from './Buildings.js';
import { Diagnostics, Gaps, History, Storage } from './Reports.js';
import { example } from './demo.js';
import './history.css';

function addressed(q: URLSearchParams) {
  const tab = q.get('tab') ?? '';
  const code = q.get('state') ?? '';
  return {
    tab: tabs.some((item) => item[0] === tab) ? tab : 'coverage',
    code: codes.includes(code) ? code : '',
    from: q.get('from') ?? '',
    to: q.get('to') ?? '',
  };
}
export function MapDataPage() {
  const read = useSurvey();
  const data = useMemo(
    () => (read.error ? undefined : read.data?.fixture ? example() : read.data),
    [read.data, read.error],
  );
  return (
    <>
      {!data && <Header title="Map Data" />}
      <DataState data={data} error={read.error} retry={read.refresh}>
        {(survey) => (
          <Dashboard key={survey.days.at(-1)?.published} survey={survey} refresh={read.refresh} />
        )}
      </DataState>
    </>
  );
}
function Dashboard({ survey, refresh }: { survey: Survey; refresh: () => void }) {
  const [place, go] = useHashQuery(addressed);
  const [initial, set] = useState<{ id?: number; changes: boolean }>({ changes: false });
  const { days } = survey;
  const { tab } = place;
  const to = days.findIndex((d) => d.day === place.to),
    end = to < 0 ? days.length - 1 : to;
  const from = days.findIndex((d) => d.day === place.from),
    start = from < 0 ? Math.max(0, end - 1) : Math.min(from, end);
  const defaultCode = days[end]?.states.CA ? 'CA' : (codes.find((k) => days[end]?.states[k]) ?? '');
  const code = place.code || (tab === 'buildings' ? defaultCode : '');
  function update(change: Partial<typeof place>) {
    const next = { ...place, ...change };
    go(next);
    const { code: state, ...params } = next;
    replaceHashQuery(Object.fromEntries(Object.entries({ ...params, state }).filter(([, v]) => v)));
  }
  function open(next: string, id?: number) {
    if (next === 'buildings') set({ id, changes: tab === 'changes' });
    update({ tab: next, code });
  }
  const period: Period = {
    days,
    code,
    start,
    end,
    select: (a, b) => update({ from: days[a]!.day, to: days[b]!.day }),
  };
  const dates = !!days.length && !['diagnostics', 'storage'].includes(tab);
  return (
    <>
      <Header title="Map Data">
        <div className="md-controls">
          {survey.fixture ? (
            <span className="md-chip">Sample data</span>
          ) : (
            days[end] && (
              <span className="md-chip">
                {days[end].cells.toLocaleString('en-US')}{' '}
                {survey.sample ? 'sample areas' : 'measured areas'}
              </span>
            )
          )}
          {dates && (
            <>
              <select
                aria-label="Region"
                value={code}
                onChange={(e) => {
                  set({ changes: false });
                  update({ code: e.target.value });
                }}
              >
                {tab !== 'buildings' && <option value="">United States</option>}
                {codes.map((k) => (
                  <option key={k} value={k}>
                    {states[k]![0]}
                  </option>
                ))}
              </select>
              <Dates period={period} />
            </>
          )}
          <button className="md-refresh" aria-label="Refresh map data" onClick={refresh}>
            <RefreshCw size={15} />
          </button>
        </div>
      </Header>
      <Tabs items={tabs} value={tab} onChange={(t) => open(t)} label="Map Data" />
      <div className="md-content">
        {tab === 'diagnostics' ? (
          <Diagnostics survey={survey} />
        ) : !days.length ? (
          <Empty title="No map measurements" />
        ) : tab === 'coverage' || tab === 'changes' ? (
          <Atlas
            key={tab}
            period={period}
            changes={tab === 'changes'}
            fixture={!!survey.fixture}
            choose={(k) => update({ code: k })}
            open={open}
          />
        ) : tab === 'buildings' ? (
          <Buildings
            key={code}
            period={period}
            fixture={!!survey.fixture}
            initial={initial.id}
            changes={initial.changes}
          />
        ) : tab === 'history' ? (
          <History period={period} open={() => open('changes')} />
        ) : tab === 'gaps' ? (
          <Gaps
            period={period}
            inspect={(k) => {
              set({ changes: false });
              update({ code: k, tab: 'buildings' });
            }}
          />
        ) : (
          <Storage survey={survey} />
        )}
      </div>
    </>
  );
}
