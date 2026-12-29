import { useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import { ArrowLeftRight, List, Maximize2, Minimize2, MapPin } from 'lucide-react';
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
import { Dates, Rows } from './common.js';
import { Viewport, type Destination, type Basemap } from './Viewport.js';
import { cell, frame } from './frame.js';
import { BuildingCard, BuildingList, SearchBox, type Location } from './Buildings.js';
import { useSurveyMap, neighborhood, type Building } from './survey.js';
import { legend, type Metric, type Hit } from './paint.js';
import { useFirstArea } from '../../api/client.js';
import { sampleId } from './demo.js';

type Props = {
  period: Period;
  changes: boolean;
  fixture: boolean;
  basemap: Basemap;
  initialZoom?: number;
  initial?: number;
  choose: (code: string) => void;
};
export function Atlas({ period, changes, fixture, basemap, initial, initialZoom, choose }: Props) {
  const { days, code, start, end } = period;
  const before = days[start]!.day,
    after = days[end]!.day;
  const [measure, pick] = useState<Metric>('Copyable');
  const [split, swipe] = useState(false);
  const [full, fill] = useState(false);
  const [list, browse] = useState(false);
  const [selected, select] = useState<Building>();
  const [pending, seek] = useState<Location | undefined>(() =>
    initial === undefined || initialZoom !== undefined ? undefined : { id: initial, name: '' },
  );
  const [target, focus] = useState<Destination>(() =>
    initial === undefined ? { code } : { center: cell(initial), zoom: initialZoom ?? 17.4 },
  );
  const [v, position] = useState(() => frame(-96, 38, 3, 800, 500));
  const [jump, request] = useState('');
  const opening = useRef(pending);
  const first = useFirstArea(fixture ? '' : jump);
  const panel = useRef<HTMLElement>(null);
  const index = useMemo(
    () => Object.fromEntries(['', ...codes].map((k) => [k, compare(days, k, start, end)])),
    [days, start, end],
  );
  const openingTile = pending && pending === opening.current;
  const data = useSurveyMap(
    v,
    period,
    fixture,
    changes || split,
    openingTile ? undefined : pending?.id,
  );
  const { layer, tiles, points, buildings, inView, failure, loading } = data;
  const destination = openingTile && tiles?.has(pending.id) ? buildings : data.destination;
  const street = layer === 'buildings';
  const current =
    selected && inView.find((b) => b.id === selected.id && b.roof[0] === selected.roof[0]);
  const metric = changes && !split ? 'Changes' : changes ? 'Copyable' : measure;
  const stats = index[code]!;
  const areas = layer === 'areas';
  const {
    n,
    copy,
    number: numbered,
    net,
  } = useMemo(() => {
    if (!areas && !street) return stats;
    const summary = { n: 0, copy: 0, number: 0, net: 0 };
    if (areas) {
      for (const [, prior, today] of points) {
        summary.n += today[0];
        summary.copy += today[1];
        summary.number += today[2];
        summary.net += today[1] - prior[1];
      }
    } else {
      for (const { today, prior } of inView) {
        if (today) summary.n++;
        if (today?.[4]) summary.number++;
        if (today?.[0] === 'direct') summary.copy++;
        if (prior?.[0] === 'direct') summary.net--;
      }
      summary.net += summary.copy;
    }
    return summary;
  }, [areas, street, stats, points, inView]);
  const previous = useRef(code);
  useLayoutEffect(() => {
    if (previous.current === code) return;
    previous.current = code;
    focus({ code });
    select(undefined);
    browse(false);
    seek(undefined);
    request('');
  }, [code]);

  useEffect(() => {
    if (!jump) return;
    const id = fixture ? sampleId(jump) : first.data?.areas[0]?.id;
    if (id === undefined) return;
    request('');
    seek({ id, name: '' });
  }, [first.data, fixture, jump]);
  useLayoutEffect(() => {
    if (!pending || !destination) return;
    if (!pending.number) {
      seek(undefined);
      focus({
        center: neighborhood(destination, pending.id),
        zoom: 17.4,
        instant: openingTile,
      });
      return;
    }
    const exact = (s?: string) =>
      s?.toLowerCase() === (pending.number + ' ' + pending.name).toLowerCase();
    const matches = destination.filter(
      (b) => b.id === pending.id && (exact(b.today?.[2]) || exact(b.prior?.[2])),
    );
    const match = matches.length === 1 ? matches[0] : undefined;
    if (match) {
      select(match);
      seek(undefined);
      focus({ center: cell(match.id, match.roof[1], match.roof[2]), zoom: 18.5 });
    }
  }, [destination, pending, openingTile]);
  useEffect(() => {
    const changed = () => fill(document.fullscreenElement === panel.current);
    const key = (e: KeyboardEvent) => {
      if (e.key === 'Escape' && !document.fullscreenElement) fill(false);
    };
    document.addEventListener('fullscreenchange', changed);
    document.addEventListener('keydown', key);
    return () => {
      document.removeEventListener('fullscreenchange', changed);
      document.removeEventListener('keydown', key);
    };
  }, []);
  async function fullscreen() {
    if (full) {
      if (document.fullscreenElement === panel.current) await document.exitFullscreen();
      fill(false);
    } else {
      try {
        await panel.current?.requestFullscreen();
      } catch {
        fill(true);
      }
    }
  }
  function hit(item?: Hit) {
    seek(undefined);
    browse(false);
    select(undefined);
    request('');
    if (!item) return;
    if ('building' in item) select(item.building);
    else if ('id' in item) {
      // A click on the map keeps that exact geographic point. Only explicit
      // shortcuts and search results may move to a different part of a cell.
      if (item.center) focus({ center: item.center, zoom: 17.4 });
      else if (layer === 'regions') focus({ center: cell(item.id), zoom: 13 });
      else seek({ id: item.id, name: '' });
    } else if (item.code !== code) choose(item.code);
    else focus({ center: states[item.code]![2], zoom: Math.max(7, v.zoom + 1) });
  }
  function reset() {
    hit();
    choose('');
    focus({ code: '' });
  }
  const error = failure ?? [first, data.shortcut].find((read) => read.error || read.paused);
  const unavailable =
    !error && !loading && ((street && !tiles?.size) || (layer === 'areas' && !points.length));
  const action = full ? 'Exit full screen' : 'Full screen';
  return (
    <section className="md-panel md-atlas" ref={panel} data-full={full}>
      <div className="md-tools">
        <SearchBox
          fixture={fixture}
          go={(p) => {
            hit();
            seek(p);
          }}
        />
        {full && <Dates period={period} />}
        <div className="md-tools-right">
          {code && !street && !!stats.n && (
            <button
              className="md-action md-view"
              aria-label="View buildings"
              title="View buildings"
              onClick={() => request(code)}
            >
              <MapPin size={15} />
              <span>View buildings</span>
            </button>
          )}
          {street && (
            <button
              className="md-action"
              aria-label="Building list"
              title="Building list"
              onClick={() => {
                select(undefined);
                browse(!list);
              }}
              aria-pressed={list}
            >
              <List size={17} />
            </button>
          )}
          {!changes && (
            <select
              aria-label="Coverage metric"
              value={measure}
              onChange={(e) => pick(e.target.value as Metric)}
            >
              {['Copyable', 'Numbered', 'Gaps'].map((k) => (
                <option key={k}>{k}</option>
              ))}
            </select>
          )}
          <button
            className="md-action md-compare"
            disabled={before === after && !split}
            aria-pressed={split}
            onClick={() => swipe(!split)}
          >
            <ArrowLeftRight size={15} />
            Before &amp; after
          </button>
          <button
            className="md-action"
            aria-label={action}
            title={action}
            onClick={() => void fullscreen()}
          >
            {full ? <Minimize2 size={16} /> : <Maximize2 size={16} />}
          </button>
        </div>
      </div>
      <Viewport
        basemap={basemap}
        loading={loading}
        failed={!!failure}
        position={position}
        zoom={v.zoom}
        destination={target}
        data={{
          layer,
          tiles: failure ? undefined : tiles,
          points: failure ? [] : points,
          buildings,
          index,
          metric,
          split,
          selected: current,
          local: basemap === 'outline',
        }}
        choose={hit}
        reset={reset}
        before={before}
        after={after}
        onGesture={() => {
          seek(undefined);
          request('');
        }}
      >
        {error ? (
          <button className="md-notice" onClick={error.refresh}>
            Coverage unavailable · Retry
          </button>
        ) : loading || first.loading || data.shortcut.loading ? (
          <span className="md-notice md-loading">Loading coverage…</span>
        ) : pending?.number && destination ? (
          <button className="md-notice" onClick={() => seek(undefined)}>
            No exact match · Close
          </button>
        ) : unavailable ? (
          <span className="md-notice">Not measured</span>
        ) : null}
        {street &&
          !failure &&
          (list ? (
            <BuildingList
              items={inView}
              choose={(b) => {
                hit({ building: b });
                focus({
                  center: cell(b.id, b.roof[1], b.roof[2]),
                  zoom: Math.max(v.zoom, 18),
                });
              }}
              close={() => browse(false)}
            />
          ) : current ? (
            <BuildingCard
              key={current.id + ':' + current.roof[0]}
              building={current}
              before={before}
              after={after}
              close={() => select(undefined)}
            />
          ) : null)}
      </Viewport>
      <div className="md-summary">
        <div className="md-stats">
          <b>
            {street ? 'In view' : areas ? 'Visible areas' : (states[code]?.[0] ?? 'United States')}
            {n ? ' · ' + amount(n) : ''}
          </b>
          <span>
            Copyable <strong>{percent(copy, n)}</strong>
          </span>
          <span>
            Numbered <strong>{percent(numbered, n)}</strong>
          </span>
          {before !== after && !!n && (
            <span>
              Net <strong className={tone(net)}>{signed(net)}</strong>
            </span>
          )}
        </div>
        <div className="md-legend">
          {legend(metric, street).map(({ name, color }) => (
            <span key={name}>
              <i style={{ background: color }} />
              {name}
            </span>
          ))}
        </div>
      </div>
      <span className="md-credit">
        U.S. Atlas · OpenFreeMap · OpenMapTiles · © OpenStreetMap contributors · Overture Maps
      </span>
    </section>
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
