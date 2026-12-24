import { useMemo } from 'react';
import type { DspSummary } from '../../../accounts/api/index.js';
import type { Visibility } from '../../api/index.js';
import {
  setDspFeature,
  setDspVisibility,
  showDspAiSupport,
  useDspFeatures,
} from '../../api/client.js';
import type {
  ConnectionEntry,
  FeatureEntry,
  PageEntry,
} from '../../../shell/frontend/runtime/features.js';
import { featureCatalog as publicCatalog } from '../../../tenancy/api/generated/access-catalog.js';
import { useChanges } from '../../../shell/frontend/runtime/changes.js';
import { useAction } from '../../../shell/frontend/runtime/useAction.js';
import { switchLabel } from './switches.js';

// AI Support isn't in the catalog: its switch shows or hides the DSP's button alone.
export const aiSupport = { id: 'ai_support', label: 'AI Support', kind: 'support' } as const;
/** What the Features tab lists, each with a panel of its own. */
export type Item = PageEntry | ConnectionEntry | typeof aiSupport;
/** Who among the DSP's people sees an optional feature or part, from the most to the fewest. */
export const sights: readonly (readonly [Visibility, string])[] = [
  ['shown', 'Everyone'],
  ['beta', 'Beta testers'],
  ['hidden', 'Hidden'],
];
/** Where `sight` comes in `sights`: the higher, the fewer people. */
export const reach = (sight: Visibility) => sights.findIndex(([each]) => each === sight);
const seenBy: Record<Visibility, string> = {
  shown: 'shown to',
  beta: 'in beta at',
  hidden: 'hidden from',
};
// What the tab shows of a DSP's features: what is switched on, and who sees what.
type Shown = { enabled: string[]; sights: Record<string, Visibility> };
type SwitchChanges = readonly { feature: string; enabled: boolean }[];
// What is switched on once `changes` are made.
function switchedAs(enabled: readonly string[], changes: SwitchChanges) {
  const on = new Set(enabled);
  for (const change of changes) {
    if (change.enabled) on.add(change.feature);
    else on.delete(change.feature);
  }
  return [...on];
}

export type FeatureSwitches = ReturnType<typeof useFeatureSwitches>;

/**
 * A DSP's features as its Features tab shows them, what each reaches, and the changes made to
 * them: each shows at once and saves behind the ones before it, and once the last is saved the
 * DSP's features are read again and `changed` is called, so the list's counts follow.
 */
export function useFeatureSwitches(dsp: DspSummary, changed: () => void) {
  const { data, error, refresh } = useDspFeatures(dsp.id);
  const custom = useMemo(() => new Set(dsp.customFeatures ?? []), [dsp.customFeatures]);
  // Each DSP gets only its own custom declarations alongside the shared catalog.
  const catalog = useMemo<readonly FeatureEntry[]>(
    () => [
      ...publicCatalog,
      ...((data?.custom ?? []).filter((entry) =>
        custom.has(entry.id),
      ) as unknown as FeatureEntry[]),
    ],
    [data?.custom, custom],
  );
  // Before the features are read, what the DSP's summary says is on.
  const before = data ? undefined : dsp.features;
  const read = useMemo<Shown>(
    () => ({
      enabled: data
        ? data.features.filter((state) => state.enabled).map((state) => state.feature)
        : (before ?? []),
      sights: Object.fromEntries(
        (data?.features ?? []).map((state) => [state.feature, state.visibility]),
      ),
    }),
    [data, before],
  );
  const { shown, change } = useChanges(read, dsp.id, () => {
    refresh();
    changed();
  });
  // AI Support's button, as the DSP's profile says, with what was switched here over it.
  const support = useChanges(!dsp.profile.aiSupportHidden, dsp.id, changed);
  const switched = (id: string) => shown.enabled.includes(id);
  const stored = (id: string): Visibility => shown.sights[id] ?? 'shown';
  const has = (feature: FeatureEntry) =>
    switched(feature.id) && (feature.kind !== 'sub' || switched(feature.page));
  // A save, saying what it did once it has.
  const saving = useAction((work: () => Promise<unknown>, _done: string) => work(), {
    success: (_work, done) => done,
  });
  return {
    error,
    /** The features are read, so they can be changed. */
    ready: Boolean(data),
    /** The DSP's own custom features. */
    custom,
    catalog,
    /** What is switched on, parts of a feature that is off included, so they come back as they
     * were. */
    enabled: shown.enabled,
    /** What the DSP has: a part only while its feature is on too. */
    has,
    isOn: (item: Item) => (item.kind === 'support' ? support.shown : has(item)),
    /** Who sees it: a part no more people than its feature, whatever its own choice. */
    reaches: (feature: FeatureEntry) =>
      feature.kind === 'sub'
        ? sights[Math.max(reach(stored(feature.page)), reach(stored(feature.id)))]![0]
        : stored(feature.id),
    /** How the DSP's connection stands. */
    connection: (connection: ConnectionEntry) => dsp.connections[connection.id] ?? 'not_connected',
    /** Switches `feature`, showing every switch it `changes`. */
    switchTo: (feature: FeatureEntry, on: boolean, changes: SwitchChanges) =>
      change(
        (value) => ({ ...value, enabled: switchedAs(value.enabled, changes) }),
        () =>
          saving.run(
            () => setDspFeature(dsp.id, feature.id, on),
            `${switchLabel(feature)} switched ${on ? 'on' : 'off'}`,
          ),
      ),
    /** Changes who sees `feature`. */
    see: (feature: FeatureEntry, to: Visibility) =>
      change(
        (value) => ({ ...value, sights: { ...value.sights, [feature.id]: to } }),
        () =>
          saving.run(
            () => setDspVisibility(dsp.id, feature.id, to),
            `${switchLabel(feature)} ${seenBy[to]} ${dsp.name}`,
          ),
      ),
    showSupport: (on: boolean) =>
      support.change(
        () => on,
        () =>
          saving.run(
            () => showDspAiSupport(dsp.id, on),
            `AI Support ${on ? 'shown to' : 'hidden from'} ${dsp.name}`,
          ),
      ),
  };
}
