import { useMemo, useState } from 'react';
import { ChevronRight, Search } from 'lucide-react';
import type { Area, Areas, Block, Info, Roof } from '../../api/history.js';
import { useAreas, useBlock } from '../../api/client.js';
import { DataState, Empty } from '../../../../core/shell/frontend/ui/index.js';
import { sampleArea, sampleBlock } from './demo.js';
import { amount, at, change, date, labels, percent, type Period } from './model.js';
import { Rows, Segments } from './common.js';
import { Viewport } from './Viewport.js';
import { frame, origin, type Frame } from './frame.js';

const palette = ['#fcd091', '#a9ccfc', '#91dcbb', '#dae2eb', '#60df9f', '#ffada8', '#c5b5f8'];
const names = ['Neither', 'Number only', 'Copyable', 'Not measured', 'Gained', 'Lost', 'Corrected'];
const modes = ['Coverage', 'Changes', 'Before & after'];
function category(info: Info | null | undefined) {
  return !info ? 3 : info[0] === 'direct' ? 2 : info[4] ? 1 : 0;
}
function eventColor(delta: string) {
  return delta === 'Gained' ? 4 : delta === 'Lost' ? 5 : delta === 'Unchanged' ? 3 : 6;
}
// Reserve the selected number first. Suppress collisions without moving any label off its roof.
function labelGrid(font: number) {
  const occupied = new Set<number>();
  const stride = Math.ceil(8192 / font) + 64;
  return (cx: number, cy: number, text: string) => {
    const x = (2 * cx) / font,
      y = (2 * cy) / font;
    const width = text.length * 0.69;
    const left = Math.floor(x - width),
      right = Math.floor(x + width);
    const top = Math.floor(y - 1),
      bottom = Math.floor(y + 1);
    for (let row = top; row <= bottom; row++)
      for (let col = left; col <= right; col++) if (occupied.has(row * stride + col)) return false;
    for (let row = top; row <= bottom; row++)
      for (let col = left; col <= right; col++) occupied.add(row * stride + col);
    return true;
  };
}
type Location = { period: Period; fixture: boolean; initial?: number; changes: boolean };
export function Buildings(props: Location) {
  const {
    period: { code, days },
    fixture,
  } = props;
  const [search, find] = useState('');
  const [query, submit] = useState('');
  const [offset, page] = useState(0);
  const result = useAreas(fixture ? '' : code, query, offset);
  const sample = fixture ? sampleArea(code, days) : undefined;
  const data: Areas | undefined = sample
    ? {
        areas: sample.name.toLowerCase().includes(query.toLowerCase()) ? [sample] : [],
        more: false,
      }
    : result.data;
  const [id, pick] = useState(props.initial);
  return (
    <>
      <div className="md-line">
        <form
          className="md-search"
          onSubmit={(e) => {
            e.preventDefault();
            submit(search.trim());
            page(0);
            pick(undefined);
          }}
        >
          <input
            type="search"
            placeholder="Area or ZIP"
            aria-label="Area or ZIP"
            value={search}
            onChange={(e) => {
              find(e.target.value);
              if (!e.target.value) {
                submit('');
                page(0);
                pick(undefined);
              }
            }}
          />
          <button aria-label="Search areas">
            <Search size={16} />
          </button>
        </form>
        {data && data.areas.length > 0 && (
          <select
            aria-label="Area"
            value={id ?? data.areas[0]!.id}
            onChange={(e) => pick(Number(e.target.value))}
          >
            {data.areas.map((a) => (
              <option key={a.id} value={a.id}>
                {a.name}
                {fixture ? '' : ' · ' + Math.floor(a.id / 16384) + ' / ' + (a.id % 16384)}
              </option>
            ))}
          </select>
        )}
        {(offset > 0 || data?.more) && (
          <div className="md-options">
            <button
              disabled={!offset}
              onClick={() => {
                page(offset - 256);
                pick(undefined);
              }}
            >
              Previous
            </button>
            <button
              disabled={!data?.more}
              onClick={() => {
                page(offset + 256);
                pick(undefined);
              }}
            >
              Next
            </button>
          </div>
        )}
      </div>
      <DataState data={data} error={result.error} retry={result.refresh}>
        {({ areas }) => {
          const area = areas.find((a) => a.id === id) ?? areas[0];
          return area ? (
            <Detail key={area.id} area={area} {...props} />
          ) : (
            <Empty title="No measured areas" />
          );
        }}
      </DataState>
    </>
  );
}
function Detail({ area, fixture, period, changes }: Location & { area: Area }) {
  const detail = useBlock(fixture ? undefined : area.id);
  const demo = useMemo(() => (fixture ? sampleBlock(area.id) : undefined), [fixture, area.id]);
  return (
    <DataState data={demo ?? detail.data} error={detail.error} retry={detail.refresh}>
      {(data) => <Street area={area} block={data} period={period} changes={changes} />}
    </DataState>
  );
}
function Street({
  block,
  period,
  area,
  changes,
}: {
  block: Block;
  period: Period;
  area: Area;
  changes: boolean;
}) {
  const before = period.days[period.start]!.day,
    after = period.days[period.end]!.day;
  const [mode, setMode] = useState(changes ? 'Changes' : 'Coverage');
  const [filter, show] = useState('All');
  const [index, select] = useState<number>();
  const [skip, scroll] = useState(0);

  const all = useMemo(
    () =>
      block.roofs
        .map((roof, i) => {
          const prior = at(roof, before)?.[1],
            event = at(roof, after),
            today = event?.[1];
          return { i, roof, prior, today, event, delta: change(prior, today) };
        })
        .filter((item) => item.prior || item.today),
    [block, before, after],
  );
  const visible = useMemo(
    () =>
      all.filter(
        (r) =>
          filter === 'All' ||
          names[category(r.today)] === filter ||
          (filter === 'Changed' && r.delta !== 'Unchanged'),
      ),
    [all, filter],
  );
  const selected =
    visible.find((r) => r.i === index) ??
    visible.find((r) => r.delta === 'Gained') ??
    visible.find((r) => r.delta === 'New building' && r.today?.[0] === 'direct') ??
    visible.find((r) => r.today?.[0] === 'direct') ??
    visible[0];
  const stats = area.series.findLast((r) => r[0] <= after);
  const split = mode === 'Before & after';
  function centered(roof: Roof, zoom: number) {
    return frame(origin, zoom, (0.5 - roof[1] / 4096) * zoom, (0.5 - roof[2] / 4096) * zoom);
  }
  const [target, focus] = useState(() => ({
    key: 0,
    initial: selected ? centered(selected.roof, block.roofs.length > 600 ? 9 : 3) : origin,
  }));
  function center(roof: Roof) {
    focus({ key: target.key + 1, initial: centered(roof, block.roofs.length > 600 ? 14 : 5) });
  }
  const roads = useMemo(() => block.roads.join(''), [block]);
  function draw(old: boolean, v: Frame, scale: number) {
    const x = 2048 - (2048 + 4096 * v.x) / v.zoom,
      y = 2048 - (2048 + 4096 * v.y) / v.zoom;
    const size = 4096 / v.zoom;
    const font = (scale * 0.94) / v.zoom;
    const reserve = labelGrid(font);
    const label = (old ? selected?.prior : selected?.today)?.[1];
    if (selected && label) reserve(selected.roof[1], selected.roof[2], label);
    return (
      <svg viewBox={[x, y, size, size].join(' ')} aria-label={area.name + ' buildings'}>
        <path d={roads} fill="none" stroke="#d1dae6" strokeWidth={36} />
        <path d={roads} fill="none" stroke="white" strokeWidth={31} />
        {v.zoom >= 2 &&
          block.names?.map(([name, x, y, rotation]) => (
            <text
              key={name}
              x={x}
              y={y}
              transform={'rotate(' + rotation + ' ' + x + ' ' + y + ')'}
              fontSize={Math.min(29, scale / v.zoom)}
              textAnchor="middle"
              dominantBaseline="central"
              fill="#516177"
              stroke="white"
              strokeWidth={5 / v.zoom}
              paintOrder="stroke"
            >
              {name}
            </text>
          ))}
        {visible.map(({ i, roof: [path, cx, cy], prior, today, delta }) => {
          if (cx < x - size || cx > x + size * 2 || cy < y - size || cy > y + size * 2) return null;
          const info = old ? prior : today;
          const color = mode === 'Changes' ? eventColor(delta) : category(info);
          const active = selected?.i === i;
          return (
            <g key={i} className="md-house" onClick={() => select(i)}>
              <path
                d={path}
                fillRule="evenodd"
                fill={palette[color]}
                stroke={active ? '#164df9' : '#49667d'}
                strokeOpacity={active ? 1 : 0.48}
                strokeWidth={active ? 2.6 : 0.65}
                vectorEffect="non-scaling-stroke"
              >
                <title>
                  {info?.[2] || info?.[1] || names[color]} · {delta}
                </title>
              </path>
              {info?.[1] &&
                (active ||
                  (v.zoom >= (block.roofs.length > 600 ? 5 : 2) && reserve(cx, cy, info[1]))) && (
                  <text
                    x={cx}
                    y={cy}
                    fontWeight="650"
                    fill="#163347"
                    textAnchor="middle"
                    dominantBaseline="central"
                    fontSize={font}
                  >
                    {info[1]}
                  </text>
                )}
            </g>
          );
        })}
      </svg>
    );
  }
  const atPage = skip >= visible.length ? 0 : skip;
  return (
    <>
      <div className="md-duo">
        <section className="md-panel md-atlas">
          <div className="md-line">
            <Segments label="Building map" options={modes} value={mode} choose={setMode} />
            <select
              aria-label="Filter buildings"
              value={filter}
              onChange={(e) => {
                show(e.target.value);
                focus({ key: target.key + 1, initial: origin });
                scroll(0);
                select(undefined);
              }}
            >
              {['All', 'Copyable', 'Number only', 'Neither', 'Changed'].map((k) => (
                <option key={k}>{k}</option>
              ))}
            </select>
          </div>
          <Viewport
            key={target.key}
            initial={target.initial}
            before={before}
            after={after}
            draw={draw}
            split={split}
            street
          />
          <div className="md-legend">
            {(mode === 'Changes' ? [4, 5, 6, 3] : [2, 1, 0, 3]).map((i) => (
              <span key={i}>
                <i style={{ background: palette[i] }} />
                {mode === 'Changes' && i === 3
                  ? 'Unchanged'
                  : mode === 'Changes' && i === 6
                    ? 'Other changes'
                    : names[i]}
              </span>
            ))}
          </div>
        </section>
        <div className="md-stack">
          <section className="md-panel">
            <div className="md-line">
              <h2>{area.name}</h2>
              <b className="md-chip">{stats ? percent(stats[2], stats[1]) : 'Not measured'}</b>
            </div>
            {stats && (
              <Rows
                items={[
                  ['Buildings', amount(stats[1])],
                  ['Copyable', amount(stats[2])],
                  ['Number only', amount(stats[3] - stats[2])],
                  ['Neither', amount(stats[1] - stats[3])],
                ]}
              />
            )}
          </section>
          {selected ? (
            <section className="md-panel">
              <div className="md-line">
                <h2>Building</h2>
                <b className="md-chip">{selected.delta}</b>
              </div>
              <strong className="md-address">
                {selected.today?.[2] || 'Building ' + (selected.i + 1)}
              </strong>
              {selected.prior?.[2] && selected.prior[2] !== selected.today?.[2] && (
                <small>
                  {date(before)} · {selected.prior[2]}
                </small>
              )}
              <div className="md-table">
                <table>
                  <thead>
                    <tr>
                      <th></th>
                      <th>{date(before)}</th>
                      <th>{date(after)}</th>
                    </tr>
                  </thead>
                  <tbody>
                    <tr>
                      <td>Number</td>
                      {[selected.prior, selected.today].map((r, i) => (
                        <td key={i}>{r ? r[1] || (r[4] ? 'Yes' : 'No') : '—'}</td>
                      ))}
                    </tr>
                    <tr>
                      <td>Copyable</td>
                      {[selected.prior, selected.today].map((r, i) => (
                        <td key={i}>{r ? (r[0] === 'direct' ? 'Yes' : 'No') : '—'}</td>
                      ))}
                    </tr>
                  </tbody>
                </table>
              </div>
              <Rows
                items={[
                  ['Result', selected.today ? labels[selected.today[0]] : 'Not measured'],
                  ['Source', selected.today?.[3] ?? '—'],
                  ['Last recorded', selected.event?.[0] ?? '—'],
                ]}
              />
              <button className="md-primary" onClick={() => center(selected.roof)}>
                Zoom to building
              </button>
            </section>
          ) : (
            <Empty title="No matching buildings" />
          )}
        </div>
      </div>
      <section className="md-panel">
        <div className="md-line">
          <h2>Buildings · {amount(visible.length)}</h2>
          <div className="md-options">
            <button disabled={!atPage} onClick={() => scroll(atPage - 20)}>
              Previous
            </button>
            <button disabled={atPage + 20 >= visible.length} onClick={() => scroll(atPage + 20)}>
              Next
            </button>
          </div>
        </div>
        <div className="md-table">
          <table>
            <thead>
              <tr>
                <th>Building</th>
                <th>{date(before)}</th>
                <th>{date(after)}</th>
                <th>Change</th>
              </tr>
            </thead>
            <tbody>
              {visible.slice(atPage, atPage + 20).map((r) => (
                <tr key={r.i} data-active={selected === r}>
                  <td>
                    <button
                      className="md-link"
                      onClick={() => {
                        select(r.i);
                        center(r.roof);
                      }}
                    >
                      {r.today?.[2] || r.prior?.[2] || 'Building ' + (r.i + 1)}
                      <ChevronRight size={14} />
                    </button>
                  </td>
                  <td>{names[category(r.prior)]}</td>
                  <td>{names[category(r.today)]}</td>
                  <td>{r.delta}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      </section>
      <span className="md-credit">
        OpenFreeMap · OpenMapTiles · © OpenStreetMap contributors · Overture Maps
      </span>
    </>
  );
}
