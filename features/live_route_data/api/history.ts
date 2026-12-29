// Compact positional rows in the offline survey. Days are calendar dates at the
// publisher. "Gained" and "lost" count transitions on existing footprints only.
export type Counts = [
  assessed: number,
  copyable: number,
  numbered: number,
  boundary: number,
  missing: number,
  conflict: number,
  gained: number,
  lost: number,
  corrected: number,
  added: number,
  removed: number,
];
export type Day = {
  day: string;
  states: Record<string, Counts>;
  base: string;
  edition: string;
  shared: string;
  cells: number;
  updated: number;
  written: number;
  archive: number;
  published: string;
  seconds: number;
};
export type Survey = {
  days: Day[];
  size: number;
  base: string | null;
  sample?: boolean;
  streets?: boolean;
  fixture?: boolean;
};
export type Area = {
  state?: string;
  id: number;
  name: string;
  series: [string, number, number, number][];
};
export type Areas = { areas: Area[]; more: boolean };
export type Info = [
  status: 'direct' | 'number' | 'missing' | 'boundary' | 'conflict',
  label: string,
  address: string,
  source: string,
  numbered: boolean,
];
export type Roof = [path: string, x: number, y: number, events: [string, Info | null][]];
export type Place = { name: string; id: number };
export type Totals = [buildings: number, direct: number, numbered: number];
export type Cell = [id: number, before: Totals, after: Totals];
export type Block = { roads: string[]; roofs: Roof[]; names?: [string, number, number, number][] };

export const buckets = [25, 50, 75, 100, 150, 250, 500, 1000, 2000, Infinity];
export type Usage = {
  direct: number;
  nearby: number;
  missing: number;
  failed: number;
  copies: number;
  times: number[];
};
export type Lookups = { since: number; desktop: Usage; mobile: Usage };
