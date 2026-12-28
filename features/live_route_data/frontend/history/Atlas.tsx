import { useMemo, useState } from 'react';
import { ChevronRight, MapPinned, X } from 'lucide-react';
import {
  amount,
  codes,
  compare,
  percent,
  signed,
  states,
  tone,
  type Comparison,
  type Period,
} from './model.js';
import { Bar, Metrics, Rows, Segments } from './common.js';
import { Progress } from './Progress.js';
import { Viewport } from './Viewport.js';
import { frame, origin, type Frame } from './frame.js';
import type { Area } from '../../api/history.js';
import { useAreas, useClusters } from '../../api/client.js';
import { sampleArea } from './demo.js';
import { DataState } from '../../../../core/shell/frontend/ui/index.js';

const colors = {
  Copyable: ['#d9f1e9', '#aee6d4', '#76d0b2', '#46b693', '#178968', '#08604e'],
  Numbered: ['#e0ebff', '#bfdbff', '#8dbcf8', '#5695fc', '#2867d6', '#173f97'],
  Gaps: ['#fff2cf', '#ffe0a0', '#ffc771', '#f6a143', '#be651e', '#8a410e'],
  Changes: ['#de737d', '#f8bda9', '#e1e6ed', '#abe5cc', '#56c092', '#10845f'],
};
function swatch(metric: string, ratio: number | undefined) {
  if (ratio === undefined) return ['#e8ecf1', '#5f6c7a'];
  const steps =
    metric === 'Changes'
      ? [-0.5, 0, 0.000001, 0.25, 0.6]
      : metric === 'Gaps'
        ? [8, 15, 20, 25, 35]
        : [65, 75, 80, 85, 90];
  const i = steps.filter((n) => ratio >= n).length;
  return [colors[metric as keyof typeof colors][i], i > 3 ? 'white' : '#173044'];
}
function rate(metric: string, n: number, c: number, h: number) {
  return n ? (100 * (metric === 'Gaps' ? n - c : metric === 'Numbered' ? h : c)) / n : undefined;
}

// Albers USA, matching the inset projection of the Census state boundaries.
function pin(code: string, id: number) {
  const x = Math.floor(id / 16384) + 0.5,
    y = (id % 16384) + 0.5;
  const lon = (x / 16384) * 360 - 180,
    lat = (Math.atan(Math.sinh(Math.PI * (1 - y / 8192))) * 180) / Math.PI;
  const [p1, p2, cx, cy, rot, z, ox, oy] =
    code === 'AK'
      ? ([55, 65, -2, 58.5, 154, 0.35, -0.307, 0.201] as const)
      : code === 'HI'
        ? ([8, 18, -3, 19.9, 157, 1, -0.205, 0.212] as const)
        : ([29.5, 45.5, -0.6, 38.7, 96, 1, 0, 0] as const);
  const r = Math.PI / 180,
    n = (Math.sin(p1 * r) + Math.sin(p2 * r)) / 2,
    c = 1 + Math.sin(p1 * r) * Math.sin(p2 * r);
  const project = (l: number, t: number) => {
    const radius = Math.sqrt(c - 2 * n * Math.sin(t * r)) / n;
    return [radius * Math.sin(l * r * n), radius * Math.cos(l * r * n)] as const;
  };
  const [a, b] = project(cx, cy),
    [d, e] = project(((lon + rot + 540) % 360) - 180, lat);
  return [(ox + z * (d - a)) * 1300 + 487.5, (oy + z * (e - b)) * 1300 + 305];
}
type Props = {
  period: Period;
  changes: boolean;
  fixture: boolean;
  choose: (code: string) => void;
  open: (tab: string, tile?: number) => void;
};
export function Atlas({ period, changes, fixture, choose, open }: Props) {
  const { days, code, start, end } = period;
  const [measure, pick] = useState('Copyable');
  const [mode, setMode] = useState(changes ? 'Net change' : 'States');
  const [rank, sort] = useState('Gains');
  const areas = mode === 'Areas';
  const split = mode === 'Before & after';
  const metric = changes && !split ? 'Changes' : measure;
  const labels =
    metric === 'Changes'
      ? ['< −0.5 pp', 'Loss', 'Steady', '< +0.25', '+0.25–0.6', '+0.6 pp']
      : metric === 'Gaps'
        ? ['<8%', '8–15', '15–20', '20–25', '25–35', '35%+']
        : ['<65%', '65–75', '75–80', '80–85', '85–90', '90%+'];
  const index = useMemo(
    () => Object.fromEntries(codes.map((k) => [k, compare(days, k, start, end)])),
    [days, start, end],
  );
  const stats = code ? index[code]! : compare(days, '', start, end);
  const regional = useAreas(areas && !fixture ? code : '', '', 0);
  const clusters = useClusters(areas && !fixture && !code ? days[end]!.day : '');
  const list = code ? regional : clusters;
  const ranked = codes
    .filter((k) => (rank === 'Gains' ? index[k]!.net > 0 : index[k]!.net < 0))
    .sort((a, b) => (index[b]!.net - index[a]!.net) * (rank === 'Gains' ? 1 : -1))
    .slice(0, 5);
  function areaView() {
    if (!areas || !code) return origin;
    const [x, y] = states[code]![2];
    const zoom = ['TX', 'CA', 'AK'].includes(code) ? 3 : 5;
    return frame(origin, zoom, ((490 - x) * zoom) / 1080, ((307 - y) * zoom) / 635);
  }
  function draw(old: boolean, view: Frame, points: Area[]) {
    const map = codes.map((k) => {
      const s = index[k]!,
        d = old ? s.before : s;
      const ratio = metric === 'Changes' ? s.pp : rate(metric, d.n, d.copy, d.number);
      const [name, path, [x, y, lx, ly]] = states[k]!;
      const [fill, ink] = swatch(metric, ratio);
      return { k, name, path, x, y, lx, ly, fill, ink, ratio };
    });
    return (
      <svg viewBox="-50 -10 1080 635" aria-label="United States coverage">
        <g
          transform={
            'translate(' +
            (490 + 1080 * view.x) +
            ' ' +
            (307 + 635 * view.y) +
            ') scale(' +
            view.zoom +
            ') translate(-490 -307)'
          }
        >
          {map.map(({ k, name, path, fill, ratio }) => (
            <path
              key={k}
              d={path}
              fill={areas ? '#e1e8ee' : fill}
              stroke={code === k ? '#204d96' : 'white'}
              strokeWidth={code === k ? 3 : 1.6}
              vectorEffect="non-scaling-stroke"
              className="md-land"
              onClick={() => choose(k)}
            >
              <title>
                {name} ·{' '}
                {ratio === undefined
                  ? 'Not measured'
                  : ratio.toFixed(metric === 'Changes' ? 2 : 1) +
                    (metric === 'Changes' ? ' pp' : '%')}
              </title>
            </path>
          ))}
          {!areas &&
            map.map(({ k, x, y, lx, ly, fill, ink }) => (
              <g key={k} className="md-label" onClick={() => choose(k)}>
                {lx && ly && (
                  <>
                    <path d={'M' + x + ' ' + y + 'L' + lx + ' ' + ly} stroke="#83919d" />
                    <rect x={lx - 21} y={ly - 12} width="42" height="24" rx="5" fill={fill} />
                  </>
                )}
                <text
                  x={lx ?? x}
                  y={(ly ?? y) + 5}
                  textAnchor="middle"
                  fontSize="15"
                  fontWeight="700"
                  fill={ink}
                >
                  {k}
                </text>
              </g>
            ))}
          {areas &&
            points.map((area) => {
              const entry = area.series.findLast((s) => s[0] <= days[end]!.day);
              if (!entry) return null;
              const [, n, c, h] = entry;
              const state = area.state ?? code;
              const [x, y] = fixture ? states[state]![2] : pin(state, area.id);
              return (
                <circle
                  key={area.id}
                  cx={x}
                  cy={y}
                  r={7 / Math.sqrt(view.zoom)}
                  stroke="#263f59"
                  fill={swatch(metric, rate(metric, n, c, h))[0]}
                  className="md-land"
                  onClick={() => (code ? open('buildings', area.id) : choose(state))}
                >
                  <title>
                    {area.name} · {percent(c, n)}
                  </title>
                </circle>
              );
            })}
        </g>
      </svg>
    );
  }
  return (
    <>
      <Metrics stats={stats} changes={changes} />
      <div className="md-duo">
        <section className="md-panel md-atlas">
          <div className="md-line">
            {changes ? (
              <h2>Copyable</h2>
            ) : (
              <Segments
                label="Coverage metric"
                options={['Copyable', 'Numbered', 'Gaps']}
                value={measure}
                choose={pick}
              />
            )}
            <Segments
              label="Map layer"
              options={changes ? ['Net change', 'Before & after'] : ['States', 'Areas']}
              value={mode}
              choose={(v) => {
                setMode(v);
              }}
            />
          </div>
          <DataState
            data={
              !areas
                ? { areas: [], more: false }
                : fixture
                  ? {
                      areas: (code ? [code] : codes).map((state) => ({
                        ...sampleArea(state, days),
                        state,
                      })),
                      more: false,
                    }
                  : list.data
            }
            error={list.error}
            retry={list.refresh}
          >
            {(data) => (
              <>
                <Viewport
                  key={areas ? code : 'national'}
                  initial={areaView()}
                  draw={(old, v) => draw(old, v, data.areas)}
                  split={split}
                  before={days[start]!.day}
                  after={days[end]!.day}
                />
                {areas && data.more && (
                  <button className="md-link" onClick={() => open('buildings')}>
                    Browse all areas
                  </button>
                )}
              </>
            )}
          </DataState>
          <div className="md-legend">
            {[...colors[metric as keyof typeof colors], '#e8ecf1'].map((color, i) => (
              <span key={color}>
                <i style={{ background: color }} />
                {labels[i] ?? 'Not measured'}
              </span>
            ))}
          </div>
        </section>
        <div className="md-stack">
          {code ? (
            <>
              <section className="md-panel">
                <div className="md-line">
                  <h2>{states[code]![0]}</h2>
                  <button
                    aria-label="All states"
                    onClick={() => {
                      choose('');
                      if (areas) setMode('States');
                    }}
                  >
                    <X size={17} />
                  </button>
                </div>
                <strong className="md-big">{percent(stats.copy, stats.n)}</strong>
                <small>
                  {stats.n
                    ? amount(stats.copy) + ' of ' + amount(stats.n) + ' copyable'
                    : 'Not measured'}
                </small>
                <Bar value={stats.copy / stats.n} />
                <Rows
                  items={[
                    ['Numbered', amount(stats.number)],
                    ['Number only', amount(stats.only)],
                    ['Neither', amount(stats.n - stats.number)],
                  ]}
                />
                <button
                  className="md-primary"
                  disabled={!stats.n}
                  onClick={() => open('buildings')}
                >
                  <MapPinned size={16} />
                  View buildings
                </button>
              </section>
              <section className="md-panel">
                <h2>Change</h2>
                <Deltas stats={stats} />
              </section>
            </>
          ) : (
            <>
              <section className="md-panel">
                <div className="md-line">
                  <h2>{changes ? 'Net change' : 'Coverage goal'}</h2>
                  <b className="md-chip">{changes ? 'Copyable' : '90%'}</b>
                </div>
                <div className="md-line">
                  <strong className="md-big">
                    {changes ? signed(stats.net) : percent(stats.copy, stats.n)}
                  </strong>
                  <b className={tone(stats.pp ?? 0)}>
                    {stats.pp === undefined ? '—' : signed(Number(stats.pp.toFixed(2))) + ' pp'}
                  </b>
                </div>
                <Bar value={stats.copy / (stats.n * 0.9)} />
                <small>
                  {amount(Math.max(0, Math.ceil(stats.n * 0.9) - stats.copy))} matches to 90%
                </small>
              </section>
              <section className="md-panel">
                <div className="md-line">
                  <h2>By state</h2>
                  <Segments
                    label="State ranking"
                    options={['Gains', 'Losses']}
                    value={rank}
                    choose={sort}
                  />
                </div>
                {ranked.map((k) => (
                  <button className="md-rank" key={k} onClick={() => choose(k)}>
                    <b>{k}</b>
                    <span>{states[k]![0]}</span>
                    <strong className={tone(index[k]!.net)}>{signed(index[k]!.net)}</strong>
                    <ChevronRight size={16} />
                  </button>
                ))}
                {!ranked.length && <small>No {rank.toLowerCase()}</small>}
                <button className="md-link" onClick={() => open('gaps')}>
                  Review gaps <ChevronRight size={14} />
                </button>
              </section>
            </>
          )}
        </div>
      </div>
      <Progress period={period} open={() => open('history')} />
      <a className="md-credit" href="https://github.com/topojson/us-atlas">
        U.S. Atlas · Census boundaries
      </a>
    </>
  );
}
export function Deltas({ stats: s }: { stats: Comparison }) {
  return (
    <Rows
      items={[
        ['Gained', <span className="md-up">{signed(s.gained)}</span>],
        ['Lost', <span className="md-down">{signed(-s.lost)}</span>],
        ['Corrections', amount(s.corrected)],
        ['New buildings', amount(s.added)],
        ['Net from outline changes', signed(s.net - s.gained + s.lost)],
        ['Removed buildings', amount(s.removed)],
      ]}
    />
  );
}
