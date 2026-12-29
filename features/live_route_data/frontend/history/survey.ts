import { useMemo } from 'react';
import type { Area, Block, Cell, Info, Roof, Totals } from '../../api/history.js';
import { useBlocks } from './blocks.js';
import { useCells, useClusters } from '../../api/client.js';
import { sampleArea, sampleBlock } from './demo.js';
import { at, change, codes, type Period } from './model.js';
import { cell, project, viewport, type Frame } from './frame.js';

export type Building = {
  id: number;
  roof: Roof;
  prior?: Info | null;
  today?: Info | null;
  delta: string;
};
const empty: Totals = [0, 0, 0];
function totals(spot: Area | undefined, day: string): Totals {
  const event = spot?.series.findLast((row) => row[0] <= day);
  return event ? [event[1], event[2], event[3]] : empty;
}
// A zoom-8 group's representative street tile may change with a new
// measurement. Match using the group itself, not that representative.
function merge(previous: Area[], now: Area[], before: string, after: string): Cell[] {
  const groups = new Map<string, Cell>();
  for (const [i, rows] of [previous, now].entries())
    for (const spot of rows) {
      const [x, y] = cell(spot.id);
      const key = spot.state + '/' + Math.floor(x / 64) + '/' + Math.floor(y / 64);
      const row: Cell = groups.get(key) ?? [spot.id, empty, empty];
      row[0] = spot.id;
      if (i) row[2] = totals(spot, after);
      else row[1] = totals(spot, before);
      groups.set(key, row);
    }
  return [...groups.values()];
}

function measured(tiles: Map<number, Block> | undefined, before: string, after: string) {
  const items: Building[] = [];
  tiles?.forEach((block, id) => {
    for (const roof of block.roofs) {
      const prior = at(roof, before)?.[1],
        today = at(roof, after)?.[1];
      if (today || prior) items.push({ id, roof, prior, today, delta: change(prior, today) });
    }
  });
  return items;
}

export function useSurveyMap(
  v: Frame,
  period: Period,
  fixture: boolean,
  compare: boolean,
  target?: number,
) {
  const { layer, query } = viewport(v);
  const { days, start, end } = period;
  const before = days[start]!.day,
    after = days[end]!.day;
  const regional = !fixture && layer === 'regions';
  const prior = useClusters(regional && compare && before !== after ? before : '');
  const current = useClusters(regional ? after : '');
  const areas = useCells(
    !fixture && layer === 'areas' ? query + '&from=' + before + '&to=' + after : '',
  );
  const blocks = useBlocks(
    !fixture && layer === 'buildings' ? query : '',
    fixture ? undefined : target,
  );
  const sample = useMemo(
    () => (fixture ? codes.map((state) => ({ ...sampleArea(state, days), state })) : []),
    [fixture, days],
  );
  const ids = useMemo(
    () =>
      sample.filter((a) => {
        const [x, y] = cell(a.id);
        return (
          x + 0.5 > v.left &&
          x - 0.5 < v.left + v.width / v.scale &&
          y + 0.5 > v.top &&
          y - 0.5 < v.top + v.height / v.scale
        );
      }),
    [sample, v],
  );
  const demo = useMemo(
    () =>
      layer === 'buildings' && fixture
        ? new Map(ids.map((area) => [area.id, sampleBlock(codes.indexOf(area.state))]))
        : undefined,
    [ids, layer, fixture],
  );
  // During an edge crossing keep the overlapping roofs on screen while
  // the next window loads. A failed read never retains stale measurements.
  const tiles =
    layer === 'buildings'
      ? (demo ?? blocks.data ?? (blocks.loading ? blocks.stale : undefined))
      : undefined;
  const points = useMemo(() => {
    if (layer === 'regions') {
      const latest = current.data?.areas ?? sample;
      if (!fixture && compare && before !== after && !prior.data) return [];
      return merge(prior.data?.areas ?? latest, latest, before, after);
    }
    if (layer !== 'areas') return [];
    return areas.data ?? ids.map((a): Cell => [a.id, totals(a, before), totals(a, after)]);
  }, [layer, current.data, prior.data, sample, before, after, areas.data, ids, fixture, compare]);
  const buildings = useMemo(() => measured(tiles, before, after), [tiles, before, after]);
  const destination = useMemo(() => {
    if (target === undefined) return;
    if (tiles?.has(target)) return buildings;
    if (fixture) {
      const spot = sample.find((area) => area.id === target);
      if (spot)
        return measured(new Map([[target, sampleBlock(codes.indexOf(spot.state))]]), before, after);
    }
    if (blocks.shortcut.data) return measured(blocks.shortcut.data, before, after);
  }, [target, tiles, buildings, fixture, sample, blocks.shortcut.data, before, after]);
  const inView = useMemo(
    () =>
      buildings.filter(({ id, roof }) => {
        const [x, y] = project(v, cell(id, roof[1], roof[2]));
        return x >= 0 && x < v.width && y >= 0 && y < v.height;
      }),
    [buildings, v],
  );
  const reads =
    layer === 'regions'
      ? [prior, current]
      : layer === 'areas'
        ? [areas]
        : layer === 'buildings'
          ? [blocks]
          : [];
  const failure = reads.find((r) => r.error || r.paused);
  return {
    layer,
    tiles,
    points,
    buildings,
    destination,
    shortcut: blocks.shortcut,
    inView,
    loading: reads.some((r) => r.loading),
    failure,
  };
}
export type SurveyMap = {
  layer: ReturnType<typeof viewport>['layer'];
  tiles?: Map<number, Block>;
  points: Cell[];
  buildings: Building[];
};

// An explicit area shortcut should open among buildings. A tile's geometric
// center can be the ocean or a freeway. Count every measured roof equally.
export function neighborhood(buildings: Building[], id: number) {
  const groups = new Map<number, { count: number; x: number; y: number }>();
  for (const b of buildings) {
    if (b.id !== id || !b.today) continue;
    const [, x, y] = b.roof;
    const key = Math.floor(x / 256) * 16 + Math.floor(y / 256);
    const group = groups.get(key) ?? { count: 0, x: 0, y: 0 };
    group.count++;
    group.x += x;
    group.y += y;
    groups.set(key, group);
  }
  let best;
  for (const group of groups.values()) if (!best || group.count > best.count) best = group;
  return best ? cell(id, best.x / best.count, best.y / best.count) : cell(id);
}
