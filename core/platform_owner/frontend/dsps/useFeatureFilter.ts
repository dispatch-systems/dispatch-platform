import {
  subsOf,
  type ConnectionEntry,
  type FeatureEntry,
  type PageEntry,
} from '../../../shell/frontend/runtime/features.js';
import { useUpdateState } from '../../../shell/frontend/runtime/navigation-state.js';
import { aiSupport, type FeatureSwitches, type Item } from './useFeatureSwitches.js';

const byLabel = (a: { label: string }, b: { label: string }) => a.label.localeCompare(b.label);
function grouped(
  catalog: readonly FeatureEntry[],
  custom: ReadonlySet<string>,
): [string, readonly Item[]][] {
  return [
    [
      'Features',
      [
        ...catalog.filter(
          (f): f is PageEntry => f.kind === 'page' && !f.mandatory && !custom.has(f.id),
        ),
        aiSupport,
      ].sort(byLabel),
    ],
    [
      'Custom',
      catalog.filter((f): f is PageEntry => f.kind === 'page' && custom.has(f.id)).sort(byLabel),
    ],
    [
      'Connections',
      catalog.filter((f): f is ConnectionEntry => f.kind === 'connection').sort(byLabel),
    ],
    [
      'Every DSP',
      catalog.filter((f): f is PageEntry => f.kind === 'page' && !!f.mandatory).sort(byLabel),
    ],
  ];
}
export const filters = [
  ['all', 'All'],
  ['on', 'On'],
  ['off', 'Off'],
  ['beta', 'Beta'],
  ['hidden', 'Hidden'],
] as const;
type Filter = (typeof filters)[number][0];

export type FeatureFilter = ReturnType<typeof useFeatureFilter>;

/** A DSP's features in their groups, searched by name and narrowed by how they are switched. */
export function useFeatureFilter({ catalog, custom, has, isOn, reaches }: FeatureSwitches) {
  const [query, setQuery] = useUpdateState('dsp-feature-query', '');
  const [filter, setFilter] = useUpdateState<Filter>('dsp-feature-filter', 'all');
  const groups = grouped(catalog, custom);
  const items = groups.flatMap(([, members]) => members);
  // Whether `item` is among what `to` shows: in beta or hidden, a feature that is on, by itself
  // or by one of its parts that is.
  const passes = (item: Item, to: Filter) => {
    if (to === 'all') return true;
    if (to === 'on' || to === 'off') return isOn(item) === (to === 'on');
    return (
      item.kind === 'page' &&
      has(item) &&
      [item, ...subsOf(item.id, catalog).filter(has)].some((f) => reaches(f) === to)
    );
  };
  const named = (item: Item) => {
    const words = query.trim().toLowerCase();
    return [item, ...subsOf(item.id, catalog)].some((f) => f.label.toLowerCase().includes(words));
  };
  return {
    query,
    setQuery,
    filter,
    setFilter,
    /** Every one, whatever the search and filter. */
    items,
    /** How many the filter `to` shows, whatever the search. */
    count: (to: Filter) => items.filter((item) => passes(item, to)).length,
    /** The groups with any left to list. */
    listed: groups
      .map(
        ([name, members]) => [name, members.filter((m) => named(m) && passes(m, filter))] as const,
      )
      .filter(([, members]) => members.length),
  };
}
