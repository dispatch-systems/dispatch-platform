// Only the local fixture server opts in. Generate all three scales from the
// same synthetic buildings so a drill-down agrees with its state totals.
import type { Area, Block, Counts, Info, Survey } from '../../api/history.js';
import { codes, states } from './model.js';
const days = Array.from({ length: 14 }, (_, i) => '2026-12-' + (14 + i));
const total = 240;
const streets = [
  'West Ave',
  'Oak Ave',
  'Ash St',
  'Maple Dr',
  'Sailor Ave',
  'Harbor Dr',
  'Park St',
  'Coast Rd',
  'East Ave',
];
function sample(index: number, day: number, seed: number): Info {
  const score = (index * 73 + seed * 43) % total;
  const max = Math.min(
    220,
    145 +
      ((seed * 13) % 64) +
      Math.floor(day * (seed % 5 === 1 ? -0.6 : 1.3)) +
      (day === 13 ? (seed % 5 === 1 ? -3 : seed % 7) : 0),
  );
  const number = score < 221;
  const status =
    score < max
      ? 'direct'
      : !number
        ? 'missing'
        : score % 4 === 1
          ? 'boundary'
          : score % 4 === 2
            ? 'conflict'
            : 'number';
  const label = number ? String(101 + index * 2) : '';
  const street = streets[Math.floor((Math.floor(index / 15) + 1) / 2)]!;
  const address =
    status === 'direct'
      ? label + ' ' + (day === 13 && score === 15 && seed % 4 === 0 ? 'Elm St' : street)
      : '';
  return [status, label, address, 'Public map', number];
}
function series(seed: number, day: number): Counts {
  const counts: Counts = [total, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
  for (let i = 0; i < total; i++) {
    const [status, , address, , number] = sample(i, day, seed);
    const prior = sample(i, Math.max(0, day - 1), seed);
    if (number) counts[2]++;
    if (status === 'direct') {
      counts[1]++;
      if (prior[0] !== 'direct') counts[6]++;
      else if (prior[2] !== address) counts[8]++;
    } else if (prior[0] === 'direct') counts[7]++;
    if (status === 'boundary') counts[3]++;
    if (status === 'missing') counts[4]++;
    if (status === 'conflict') counts[5]++;
  }
  return counts;
}
export function example(): Survey {
  return {
    fixture: true,
    size: 347320,
    base: 'example',
    days: days.map((day, i) => ({
      day,
      states: Object.fromEntries(codes.map((code, j) => [code, series(j, i)])),
      base: 'example',
      shared: '',
      edition: '20261210_080001_pt',
      archive: 2416499975,
      published: day + 'T12:00:00Z',
      updated: 51,
      cells: 51,
      written: i ? 14090 : 280000,
      seconds: 12,
    })),
  };
}
export function sampleId(code: string) {
  const [x, y] = states[code]![2];
  return code === 'CA' ? 45291906 : Math.floor(x) * 16384 + Math.floor(y);
}
export function sampleArea(code: string, days: Survey['days']): Area {
  return {
    id: sampleId(code),
    name: code === 'CA' ? 'Ventura · 93001' : 'Oak Avenue',
    series: days.map((d) => {
      const [n, c, h] = d.states[code]!;
      return [d.day, n, c, h];
    }),
  };
}
export function sampleBlock(seed: number): Block {
  const roads = Array.from({ length: 9 }, (_, i) => 'M0 ' + i * 512 + 'h4096');
  for (let i = 0; i <= 3; i++) roads.push('M' + i * 1365 + ' 0v4096');
  const roofs: Block['roofs'] = Array.from({ length: total }, (_, i) => {
    const col = i % 15,
      row = Math.floor(i / 15);
    const x = col * 273 + 136,
      y = Math.floor(row / 2) * 512 + 149 + 214 * (row % 2);
    const shape =
      'M' +
      (x - 87) +
      ' ' +
      (y - 73) +
      'h' +
      (i % 3 === 1 ? '177v145h-177' : '103v28h74v117h-177') +
      'Z';
    const events: Block['roofs'][number][3] = [];
    days.forEach((day, d) => {
      const info = sample(i, d, seed);
      const last = events.at(-1)?.[1];
      if (last?.[0] !== info[0] || last[2] !== info[2]) events.push([day, info]);
    });
    return [shape, x, y, events];
  });
  const names: Block['names'] = streets.map((name, i) => [name, 2048, i * 512, 0]);
  return { roads, roofs, names };
}
