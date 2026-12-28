import { useState } from 'react';
import { ChevronRight } from 'lucide-react';
import { buckets, type Survey, type Usage } from '../../api/history.js';
import { useLookups } from '../../api/client.js';
import { DataState } from '../../../../core/shell/frontend/ui/index.js';
import { Bar, Metric, Rows, Segments } from './common.js';
import {
  amount,
  codes,
  compare,
  count,
  date,
  percent,
  signed,
  states,
  tone,
  type Period,
} from './model.js';
import { Progress } from './Progress.js';
import { Deltas } from './Atlas.js';

export function Gaps({ period, inspect }: { period: Period; inspect: (code: string) => void }) {
  const { days, end, code } = period;
  const day = days[end]!;
  const s = count(day, code);
  const reasons = [
    ['No house number', s.missing],
    ['Building boundary', s.boundary],
    ['Unresolved match', s.conflict],
    ['No address match', s.gap - s.missing - s.boundary - s.conflict],
  ] as const;
  const rows = codes
    .filter((k) => !code || k === code)
    .map((k) => ({ code: k, ...count(day, k) }))
    .filter((r) => r.n)
    .sort((a, b) => b.gap - a.gap);
  return (
    <>
      <div className="md-metrics">
        <Metric title="Copy gaps" value={amount(s.gap)} detail={percent(s.gap, s.n)} />
        <Metric title="Number only" value={amount(s.only)} detail={percent(s.only, s.n)} />
        <Metric
          title="Neither"
          value={amount(s.n - s.number)}
          detail={percent(s.n - s.number, s.n)}
        />
        <Metric
          title="To reach 90%"
          value={amount(Math.max(0, Math.ceil(0.9 * s.n) - s.copy))}
          detail="Direct matches"
        />
      </div>
      <section className="md-panel">
        <h2>Why copying is unavailable</h2>
        <div className="md-equal">
          {reasons.map(([title, n]) => (
            <div key={title}>
              <div className="md-line">
                {title}
                <strong>
                  {amount(n)} · {percent(n, s.gap)}
                </strong>
              </div>
              <Bar value={n / s.gap} color="#d68c27" />
            </div>
          ))}
        </div>
      </section>
      <section className="md-panel">
        <h2>Largest gaps</h2>
        <div className="md-table">
          <table>
            <thead>
              <tr>
                <th>State</th>
                <th>Number only</th>
                <th>Neither</th>
                <th>Copy gaps</th>
                <th>Copyable</th>
              </tr>
            </thead>
            <tbody>
              {rows.map((r) => (
                <tr key={r.code}>
                  <td>
                    <button className="md-link" onClick={() => inspect(r.code)}>
                      {states[r.code]![0]}
                      <ChevronRight size={14} />
                    </button>
                  </td>
                  <td>{amount(r.only)}</td>
                  <td>{amount(r.n - r.number)}</td>
                  <td>
                    <b>{amount(r.gap)}</b>
                  </td>
                  <td>{percent(r.copy, r.n)}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      </section>
    </>
  );
}
export function History({ period, open }: { period: Period; open: () => void }) {
  const { days, code, end, start, select } = period;
  const stats = compare(days, code, start, end);
  return (
    <>
      <Progress period={period} history open={open} />
      <div className="md-duo">
        <section className="md-panel">
          <h2>Daily updates</h2>
          <div className="md-table">
            <table>
              <thead>
                <tr>
                  <th>Date</th>
                  <th>Gained</th>
                  <th>Lost</th>
                  <th>Net</th>
                  <th>Corrections</th>
                  <th>Copyable</th>
                </tr>
              </thead>
              <tbody>
                {days
                  .map((d, i) => {
                    const s = count(d, code),
                      net = s.copy - count(days[Math.max(0, i - 1)]!, code).copy;
                    return (
                      <tr key={d.day} data-active={i === end}>
                        <td>
                          <button className="md-link" onClick={() => select(Math.max(i - 1, 0), i)}>
                            {d.day}
                          </button>
                        </td>
                        <td className="md-up">{i ? signed(s.gained) : '—'}</td>
                        <td className="md-down">{i ? signed(-s.lost) : '—'}</td>
                        <td className={tone(net)}>{i ? signed(net) : '—'}</td>
                        <td>{i ? amount(s.corrected) : '—'}</td>
                        <td>{percent(s.copy, s.n)}</td>
                      </tr>
                    );
                  })
                  .reverse()}
              </tbody>
            </table>
          </div>
        </section>
        <section className="md-panel">
          <h2>
            {date(days[start]!.day)} – {date(days[end]!.day)}
          </h2>
          <strong className={'md-big ' + tone(stats.net)}>{signed(stats.net)}</strong>
          <small>Net copyable buildings</small>
          <Deltas stats={stats} />
          <Rows
            items={[
              ['Previously copyable', amount(stats.before.copy)],
              ['Copyable now', amount(stats.copy)],
              ['Number labels', signed(stats.number - stats.before.number)],
            ]}
          />
          <button className="md-primary" onClick={open}>
            Show changes
          </button>
        </section>
      </div>
    </>
  );
}

function Lookups() {
  const read = useLookups();
  return (
    <DataState data={read.data} error={read.error} retry={read.refresh}>
      {(data) => {
        const total = (s: Usage) => s.direct + s.nearby + s.missing + s.failed;
        const { desktop: a, mobile: b } = data;
        const n = total(a) + total(b);
        const times = a.times.map((v, i) => v + b.times[i]!);
        const duration = (p: number) => {
          if (!n) return '—';
          let sum = 0;
          const t = buckets[times.findIndex((v) => (sum += v) >= p * n)];
          return Number.isFinite(t) ? '≤ ' + t + ' ms' : '> 2 s';
        };
        return (
          <>
            <div className="md-metrics">
              <Metric title="Lookups" value={amount(n)} detail="Client reports" />
              <Metric
                title="Direct matches"
                value={percent(a.direct + b.direct, n)}
                detail={amount(a.direct + b.direct)}
              />
              <Metric title="Copies" value={amount(a.copies + b.copies)} detail="Address copies" />
              <Metric title="95th percentile" value={duration(0.95)} detail="Click to result" />
            </div>
            <div className="md-equal">
              <section className="md-panel">
                <h2>Lookup results</h2>
                <Rows
                  items={[
                    ['Direct match', amount(a.direct + b.direct)],
                    ['Nearby suggestion', amount(a.nearby + b.nearby)],
                    ['No match', amount(a.missing + b.missing)],
                    ['Failed', amount(a.failed + b.failed)],
                  ]}
                />
              </section>
              <section className="md-panel">
                <h2>Response times</h2>
                <Rows
                  items={[
                    ['Median', duration(0.5)],
                    ['95th percentile', duration(0.95)],
                    ['99th percentile', duration(0.99)],
                    ['Since', new Date(data.since).toLocaleString()],
                  ]}
                />
              </section>
            </div>
            <section className="md-panel">
              <h2>Devices</h2>
              <div className="md-table">
                <table>
                  <thead>
                    <tr>
                      <th>Device</th>
                      <th>Lookups</th>
                      <th>Direct</th>
                      <th>Nearby</th>
                      <th>No result</th>
                      <th>Failed</th>
                      <th>Copies</th>
                    </tr>
                  </thead>
                  <tbody>
                    {[a, b].map((s, i) => (
                      <tr key={i}>
                        <td>{i ? 'Touch' : 'Desktop'}</td>
                        <td>{amount(total(s))}</td>
                        <td>{amount(s.direct)}</td>
                        <td>{amount(s.nearby)}</td>
                        <td>{amount(s.missing)}</td>
                        <td>{amount(s.failed)}</td>
                        <td>{amount(s.copies)}</td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            </section>
          </>
        );
      }}
    </DataState>
  );
}
const bytes = (n: number) =>
  n >= 1e9
    ? (n / 1e9).toFixed(2) + ' GB'
    : n >= 1e6
      ? (n / 1e6).toFixed(2) + ' MB'
      : n >= 1e3
        ? (n / 1e3).toFixed(1) + ' KB'
        : n + ' B';
export function Diagnostics({ survey }: { survey: Survey }) {
  const [tab, choose] = useState('Sources');
  const latest = survey.days.at(-1);
  const base = survey.base ?? 'Unavailable';
  return (
    <>
      <Segments
        label="Diagnostics"
        options={['Sources', 'Lookups', 'System health']}
        value={tab}
        choose={choose}
      />
      {tab === 'Lookups' ? (
        <Lookups />
      ) : !latest ? (
        <section className="md-panel">
          <h2>Map sources</h2>
          <Rows
            items={[
              ['Installed archive', base],
              ['Daily measurements', 'Unavailable'],
            ]}
          />
        </section>
      ) : (
        <>
          <div className="md-metrics">
            <Metric
              title="Measured areas"
              value={amount(latest.cells)}
              detail={amount(Object.keys(latest.states).length) + ' states & districts'}
            />
            <Metric
              title="Last publication"
              value={date(latest.day)}
              detail={new Date(latest.published).toLocaleTimeString()}
            />
            <Metric title="Run duration" value={latest.seconds + ' s'} detail="Latest update" />
            <Metric
              title="Updated tiles"
              value={amount(latest.updated)}
              detail={amount(latest.cells - latest.updated) + ' reused'}
            />
          </div>
          {tab === 'Sources' ? (
            <section className="md-panel">
              <h2>Map sources</h2>
              <Rows
                items={[
                  ['U.S. address archive', latest.base],
                  ['Street map', latest.edition],
                  ['Shared additions', latest.shared || 'Excluded'],
                  ['DSP-specific data', 'Excluded'],
                  ['Measured buildings', amount(count(latest, '').n)],
                ]}
              />
            </section>
          ) : (
            <div className="md-equal">
              <section className="md-panel">
                <h2>Published versions</h2>
                <Rows
                  items={[
                    ['Installed archive', base],
                    ['Measured archive', latest.base],
                    ['Version match', base === latest.base ? 'Yes' : 'No'],
                    ['Latest survey', latest.day],
                  ]}
                />
              </section>
              <section className="md-panel">
                <h2>Last successful run</h2>
                <Rows
                  items={[
                    ['Published', new Date(latest.published).toLocaleString()],
                    ['Detail bytes written', bytes(latest.written)],
                    ['Map history', bytes(survey.size)],
                    ['Available days', amount(survey.days.length)],
                  ]}
                />
              </section>
            </div>
          )}
        </>
      )}
    </>
  );
}
export function Storage({ survey }: { survey: Survey }) {
  const last = survey.days.at(-1)!;
  const [pace, set] = useState(10000);
  // A separate planning estimate from the compression experiment, not the measured bytes above.
  const outlook = [
    ['1 month', 31],
    ['3 months', 90],
    ['6 months', 182],
    ['1 year', 365],
  ] as const;
  const cost = (days: number) => Math.round((pace * 19.8 + 692224 / 365) * days);
  return (
    <>
      <div className="md-metrics">
        <Metric title="Map history" value={bytes(survey.size)} detail="Index on disk" />
        <Metric title="Base archive" value={bytes(last.archive)} detail="Public map data" />
        <Metric title="Latest write" value={bytes(last.written)} detail="Compressed tiles" />
        <Metric
          title="Measured buildings"
          value={amount(count(last, '').n)}
          detail={amount(last.cells) + ' areas'}
        />
      </div>
      <div className="md-line">
        <h2>Storage estimate</h2>
        <select
          aria-label="Daily changes"
          value={pace}
          onChange={(e) => set(Number(e.target.value))}
        >
          {[1000, 10000, 50000, 100000, 1000000].map((n) => (
            <option key={n} value={n}>
              {amount(n)} changes / day
            </option>
          ))}
        </select>
      </div>
      <div className="md-equal">
        <section className="md-panel">
          <h2>Projected history growth</h2>
          {outlook.map(([label, d]) => (
            <div className="md-step" key={label}>
              <div className="md-line">
                {label}
                <strong>{bytes(cost(d))}</strong>
              </div>
              <Bar value={d / 365} />
            </div>
          ))}
        </section>
        <section className="md-panel">
          <h2>Compression benchmark</h2>
          <Rows
            items={[
              ['Sample changes', '124,511'],
              ['Indexed changes', '44.6 B / change'],
              ['Compressed changes', '17.5 B / change'],
              ['Assumed average', '19.8 B / change'],
              ['Annual summaries', '0.69 MB'],
              ['New outlines & backups', 'Excluded'],
            ]}
          />
        </section>
      </div>
    </>
  );
}
