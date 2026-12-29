import type { Info, Totals } from '../../api/history.js';
import { codes, states, type Comparison } from './model.js';
import { cell, project, viewport, type Frame, type XY } from './frame.js';
import type { Building, SurveyMap } from './survey.js';

const ranges = {
  Copyable: ['#d4f0e6', '#9fdfc8', '#61c49f', '#269775', '#08604e'],
  Numbered: ['#dae9ff', '#a6cbff', '#74adff', '#3675d5', '#193f91'],
  Gaps: ['#fff3cd', '#ffdf9c', '#ffbb60', '#ec8621', '#9d4c08'],
  Changes: ['#e47178', '#e1e6ed', '#54c195'],
};
export type Metric = keyof typeof ranges;
const lightOutline = {
  Copyable: '#33836f',
  Numbered: '#3367ae',
  Gaps: '#a1581c',
  Changes: '#51667c',
};
const missing = '#d7dfe8';
const houses = ['#ffd096', '#95bffc', '#83d9b2', missing];
const changes = ['#49d191', '#fa9089', '#b6a3f0', missing];
function rate(metric: Metric, [n, c, h]: Totals, prior: Totals) {
  if (!n) return undefined;
  if (metric === 'Changes') return prior[0] ? 100 * (c / n - prior[1] / prior[0]) : undefined;
  return (100 * (metric === 'Numbered' ? h : metric === 'Gaps' ? n - c : c)) / n;
}
function shade(metric: Metric, value?: number) {
  if (value === undefined) return missing;
  if (metric === 'Changes') return ranges.Changes[Math.sign(value) + 1]!;
  const steps = metric === 'Gaps' ? [10, 15, 25, 35] : [65, 75, 85, 90];
  let band = 0;
  while (band < steps.length && value >= steps[band]!) band++;
  return ranges[metric][band]!;
}
export function legend(metric: Metric, street: boolean) {
  if (street && metric === 'Numbered')
    return [
      { name: 'Numbered', color: houses[1]! },
      { name: 'No number', color: houses[0]! },
      { name: 'Not measured', color: missing },
    ];
  if (street && metric === 'Gaps')
    return [
      { name: 'Neither', color: houses[0]! },
      { name: 'Number only', color: houses[1]! },
      { name: 'Copyable', color: '#c3e4da' },
      { name: 'Not measured', color: missing },
    ];
  const labels = street
    ? metric === 'Changes'
      ? ['Gained', 'Lost', 'Other change', 'Unchanged']
      : ['Neither', 'Number only', 'Copyable', 'Not measured']
    : metric === 'Changes'
      ? ['Loss', 'Steady', 'Gain', 'Not measured']
      : metric === 'Gaps'
        ? ['<10%', '10–15', '15–25', '25–35', '35%+', 'Not measured']
        : ['<65%', '65–75', '75–85', '85–90', '90%+', 'Not measured'];
  const colors = street ? (metric === 'Changes' ? changes : houses) : [...ranges[metric], missing];
  return labels.map((name, i) => ({ name, color: colors[i] }));
}
export function status(info?: Info | null) {
  return !info
    ? 'Not measured'
    : info[0] === 'direct'
      ? 'Copyable'
      : info[4]
        ? 'Number only'
        : 'Neither';
}
export type Hit = { code: string } | { id: number; center?: XY } | { building: Building };
type Input = SurveyMap & {
  index: Record<string, Comparison>;
  metric: Metric;
  split: boolean;
  cut: number;
  selected?: Building;
  local: boolean;
  dark: boolean;
};
const paths = new WeakMap<object, Path2D>();
function path(key: object, shape: string) {
  let item = paths.get(key);
  if (!item) {
    item = new Path2D(shape);
    paths.set(key, item);
  }
  return item;
}
function shadeRoof(metric: Metric, b: Building, info?: Info | null) {
  if (metric === 'Changes')
    return changes[
      b.delta === 'Gained' ? 0 : b.delta === 'Lost' ? 1 : b.delta === 'Unchanged' ? 3 : 2
    ]!;
  const direct = info?.[0] === 'direct';
  if (!info) return missing;
  if (metric === 'Gaps' && direct) return '#c3e4da';
  return houses[direct && metric !== 'Numbered' ? 2 : info[4] ? 1 : 0]!;
}
function labels(ctx: CanvasRenderingContext2D, left: number, right: number) {
  const occupied = new Set<number>();
  return (s: string, x: number, y: number, fill: string, force = false) => {
    const dx = ctx.measureText(s).width / 2 + 2;
    // Never let the comparison divider turn a house number into a
    // different, shorter one. Keep the roof itself available to inspect.
    if (x - dx < left || x + dx > right) return;
    const start = Math.floor((x - dx) / 5),
      end = Math.floor((x + dx) / 5);
    const top = Math.floor((y - 6) / 5),
      bottom = Math.floor((y + 6) / 5);
    if (!force)
      for (let j = top; j <= bottom; j++)
        for (let i = start; i <= end; i++) if (occupied.has(j * 32768 + i)) return;
    for (let j = top; j <= bottom; j++)
      for (let i = start; i <= end; i++) occupied.add(j * 32768 + i);
    ctx.fillStyle = fill;
    ctx.fillText(s, x, y);
  };
}

// One transparent canvas over the Live Routes basemap. Clip each date in
// screen space so dragging the comparison handle never creates a second map.
export function paint(
  ctx: CanvasRenderingContext2D,
  v: Frame,
  data: Input,
  pointer?: XY,
  opacity = 1,
) {
  const { width, height, scale } = v;
  const ratio = ctx.canvas.width / width;
  ctx.setTransform(ratio, 0, 0, ratio, 0, 0);
  ctx.textAlign = 'center';
  ctx.textBaseline = 'middle';
  const { metric, layer, tiles, points, buildings, dark, selected } = data;
  // The camera moves at display speed. A window read may still be in
  // flight. Fade out the old scale before one cell fills the entire screen.
  const ramp = (from: number, to: number) =>
    Math.min(1, Math.max(0, (v.zoom - from) / (to - from)));
  const alpha =
    opacity *
    (layer === 'states'
      ? ramp(5.9, 4.8)
      : layer === viewport(v).layer
        ? 1
        : layer === 'regions'
          ? ramp(12, 10.5)
          : layer === 'areas'
            ? ramp(15.9, 15) * ramp(9.5, 10.5)
            : ramp(14.2, 15));
  if (alpha <= 0) return;
  let hit: Hit | undefined;
  function half(old: boolean) {
    ctx.save();
    ctx.globalAlpha = alpha;
    const cut = (width * data.cut) / 100;
    const test = pointer && (!data.split || old === pointer[0] < cut) ? pointer : undefined;
    const left = data.split && !old ? cut : 0;
    const right = data.split && old ? cut : width;
    if (data.split) {
      ctx.beginPath();
      ctx.rect(left, 0, right - left, height);
      ctx.clip();
    }
    const names = labels(ctx, left, right);
    const ink = dark ? '#edf4ff' : '#273b50';
    if (layer === 'states' || (data.local && layer === 'regions')) {
      ctx.save();
      ctx.scale(scale, scale);
      ctx.translate(-v.left, -v.top);
      ctx.lineWidth = 1.2 / scale;
      ctx.strokeStyle = dark ? '#253549' : '#fff';
      const captions: [string, number, number, string][] = [];
      for (const code of codes) {
        const state = states[code]!;
        const [, shape, center, [x, y, r, b]] = state;
        if (r < v.left || b < v.top || x > v.left + width / scale || y > v.top + height / scale)
          continue;
        const stats = data.index[code]!;
        const d = old ? stats.before : stats;
        const value =
          metric === 'Changes' ? stats.pp : rate(metric, [d.n, d.copy, d.number], [0, 0, 0]);
        const color = layer === 'states' ? shade(metric, value) : dark ? '#2b4055' : '#e2e9f1';
        const boundary = path(state, shape);
        ctx.fillStyle = color;
        ctx.fill(boundary, 'evenodd');
        ctx.stroke(boundary);
        if (test && ctx.isPointInPath(boundary, test[0] * ratio, test[1] * ratio, 'evenodd'))
          hit = { code };
        const [cx, cy] = project(v, center);
        if (
          (r - x) * scale > (width < 500 ? 20 : 30) &&
          (b - y) * scale > 14 &&
          ctx.isPointInPath(boundary, cx * ratio, cy * ratio, 'evenodd')
        )
          captions.push([
            code,
            cx,
            cy,
            layer === 'states' && color !== missing && ranges[metric].indexOf(color) > 2
              ? 'white'
              : layer === 'states'
                ? '#183348'
                : ink,
          ]);
      }
      ctx.restore();
      ctx.font = '650 ' + (width < 500 ? 10 : 13) + 'px Inter, sans-serif';
      for (const row of captions) names(...row);
      // Keep Alaska and Hawaii reachable in the contiguous-US overview.
      // Their shortcuts move the real camera to their geographic bounds.
      if (
        layer === 'states' &&
        v.zoom < 4.4 &&
        v.left > 1800 &&
        v.left < 2550 &&
        v.left + width / scale > 5100
      ) {
        const small = width < 500;
        const w = small ? 60 : 104;
        for (const [i, code] of ['AK', 'HI'].entries()) {
          const state = states[code]!;
          const [l, t, r, b] = state[3],
            x = 12 + i * (w + 8),
            y = height - w * 0.8 - 16;
          const factor = Math.min(w / (r - l), (w * 0.57) / (b - t));
          const stats = data.index[code]!,
            d = old ? stats.before : stats;
          const color = shade(
            metric,
            metric === 'Changes' ? stats.pp : rate(metric, [d.n, d.copy, d.number], [0, 0, 0]),
          );
          ctx.save();
          ctx.fillStyle = dark ? '#1a283a' : '#f1f5f9';
          ctx.fillRect(x - 3, y - 4, w + 6, w * 0.8 + 10);
          ctx.translate(x, y);
          ctx.scale(factor, factor);
          ctx.translate(-l, -t);
          const outline = path(state, state[1]);
          ctx.fillStyle = color;
          ctx.fill(outline, 'evenodd');
          ctx.strokeStyle = color;
          ctx.lineWidth = 1 / factor;
          ctx.stroke(outline);
          ctx.restore();
          ctx.fillStyle = ink;
          ctx.fillText(code, x + w / 2, y + w * 0.57 + 10);
          if (test && test[0] >= x && test[0] <= x + w && test[1] >= y - 4 && test[1] <= height - 5)
            hit = { code };
        }
      }
    }
    if (layer === 'regions' || layer === 'areas') {
      ctx.font = '700 12px Inter, sans-serif';
      for (const [id, prior, today] of points) {
        const [x, y] = project(v, cell(id));
        if (x < -scale || y < -scale || x > width + scale || y > height + scale) continue;
        const value = rate(metric, old ? prior : today, prior);
        if (!prior[0] && !today[0]) continue;
        const size = layer === 'areas' ? scale : 0;
        const color = shade(metric, value);
        let badge = false;
        const edge = dark ? '#152438' : '#ffffff';
        // Preserve the exact survey boundary without masking roads and
        // labels. At city scale the pill carries the solid legend color.
        ctx.fillStyle = color;
        ctx.strokeStyle = edge;
        ctx.lineWidth = 2;
        ctx.beginPath();
        if (!size) {
          ctx.arc(x, y, 7, 0, 2 * Math.PI);
          ctx.fill();
          ctx.stroke();
        } else {
          ctx.rect(x - size / 2, y - size / 2, size, size);
          ctx.globalAlpha = alpha * (dark ? 0.22 : 0.36);
          ctx.fill();
          ctx.globalAlpha = alpha * (dark ? 0.85 : 0.75);
          ctx.strokeStyle = dark
            ? ranges[metric].indexOf(color) > 2
              ? '#d1e2ec'
              : color
            : lightOutline[metric];
          ctx.lineWidth = 1.5;
          ctx.stroke();
          if (size > 50 && value !== undefined) {
            const label = metric === 'Changes' ? value.toFixed(1) + ' pp' : Math.round(value) + '%';
            const w = ctx.measureText(label).width + 18;
            ctx.globalAlpha = alpha * Math.min(1, Math.max(0, (size - w) / 14));
            ctx.beginPath();
            ctx.roundRect(x - w / 2, y - 12, w, 24, 12);
            ctx.fillStyle = color;
            ctx.fill();
            ctx.lineWidth = dark ? 2 : 1.25;
            ctx.strokeStyle = dark ? edge : lightOutline[metric];
            ctx.stroke();
            ctx.fillStyle = ranges[metric].indexOf(color) > 2 ? '#ffffff' : '#142c42';
            ctx.fillText(label, x, y);
            if (test && size > w)
              badge = Math.abs(x - test[0]) <= w / 2 && Math.abs(y - test[1]) <= 12;
          }
          ctx.globalAlpha = alpha;
        }
        if (!test) continue;
        if (badge) hit = { id };
        else if (size && Math.max(Math.abs(x - test[0]), Math.abs(y - test[1])) <= size / 2)
          hit = { id, center: [v.left + test[0] / scale, v.top + test[1] / scale] };
        else if (!size && Math.hypot(x - test[0], y - test[1]) <= 11) hit = { id };
      }
    }
    if (layer === 'buildings' && tiles) {
      const unit = scale / 4096;
      if (data.local)
        tiles.forEach((block, id) => {
          const [x, y] = project(v, cell(id, 0, 0));
          ctx.save();
          ctx.translate(x, y);
          ctx.scale(unit, unit);
          const streets = paths.get(block) ?? path(block, block.roads.join(''));
          ctx.strokeStyle = dark ? '#233348' : '#d2ddea';
          ctx.lineWidth = 34;
          ctx.stroke(streets);
          ctx.strokeStyle = dark ? '#47586c' : 'white';
          ctx.lineWidth = 30;
          ctx.stroke(streets);
          ctx.restore();
          if (v.zoom >= 16)
            for (const [name, a, b, angle] of block.names ?? []) {
              ctx.save();
              ctx.globalAlpha = alpha * ramp(16, 16.4);
              ctx.translate(x + a * unit, y + b * unit);
              ctx.rotate((angle * Math.PI) / 180);
              ctx.font = '500 12px Inter, sans-serif';
              ctx.fillStyle = ink;
              ctx.fillText(name, 0, 0);
              ctx.restore();
            }
        });
      const captions: [string, number, number, string, boolean][] = [];
      // Roofs are grouped by tile. Project its origin just once per frame
      // and skip roofs outside this half of the comparison before drawing.
      let last = -1;
      let originX = 0,
        originY = 0;
      const margin = scale / 8;
      ctx.save();
      for (const item of buildings) {
        const { roof, id, prior, today } = item;
        const info = old ? prior : today;
        if (!info && metric !== 'Changes' && !data.split) continue;
        if (last !== id) {
          [originX, originY] = project(v, cell(id, 0, 0));
          ctx.setTransform(unit * ratio, 0, 0, unit * ratio, originX * ratio, originY * ratio);
          last = id;
        }
        const x = originX + roof[1] * unit;
        const y = originY + roof[2] * unit;
        if (x < left - margin || y < -margin || x > right + margin || y > height + margin) continue;
        const outline = path(roof, roof[0]),
          active = selected?.roof === roof;
        ctx.fillStyle = shadeRoof(metric, item, info);
        ctx.fill(outline, 'evenodd');
        ctx.lineWidth = (active ? 2.5 : 0.65) / unit;
        ctx.strokeStyle = active ? '#164df9' : '#36567770';
        ctx.stroke(outline);
        if (test && ctx.isPointInPath(outline, test[0] * ratio, test[1] * ratio, 'evenodd'))
          hit = { building: item };
        if (
          info?.[1] &&
          (active || v.zoom >= 16.6) &&
          x > left &&
          x < right &&
          y > 6 &&
          y < height - 6
        ) {
          const args: [string, number, number, string, boolean] = [
            info[1],
            x,
            y,
            '#142d43',
            active,
          ];
          if (active) captions.unshift(args);
          else captions.push(args);
        }
      }
      ctx.restore();
      ctx.font = '650 12px Inter, sans-serif';
      for (const row of captions) {
        ctx.globalAlpha = alpha * (row[4] ? 1 : ramp(16.6, 17));
        names(...row);
      }
    }
    ctx.restore();
  }
  if (data.split) half(true);
  half(false);
  return hit;
}
