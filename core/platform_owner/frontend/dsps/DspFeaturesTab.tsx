import { useEffect, useRef, useState } from 'react';
import type { DspSummary } from '../../../accounts/api/index.js';
import type { FeatureEntry } from '../../../shell/frontend/runtime/features.js';
import {
  hashQuery,
  parseHash,
  replaceHashQuery,
} from '../../../shell/frontend/runtime/navigation.js';
import { ErrorBox } from '../../../shell/frontend/ui/index.js';
import { FeatureList } from './FeatureList.js';
import { FeaturePanel } from './FeaturePanel.js';
import { FeatureSwitchDialog } from './FeatureSwitchDialog.js';
import { previewSwitch, sideEffects } from './switches.js';
import { useFeatureFilter } from './useFeatureFilter.js';
import { useFeatureSwitches } from './useFeatureSwitches.js';

// Names the chosen feature in the address, or none.
function nameInAddress(id: string) {
  const { feature = '', ...rest } = Object.fromEntries(hashQuery());
  if (feature !== id) replaceHashQuery(id ? { ...rest, feature: id } : rest);
}

// Every feature in a list beside the one chosen, searched by its name or its parts' and narrowed
// to what is on, off, in beta or hidden. The chosen one rides in the address; with none chosen,
// a wide screen shows the first listed and a phone the list alone. A change shows at once and
// saves behind it; a switch that takes other features with it asks first.
export function DspFeaturesTab({ dsp, changed }: { dsp: DspSummary; changed: () => void }) {
  const features = useFeatureSwitches(dsp, changed);
  const { catalog, enabled, switchTo } = features;
  const list = useFeatureFilter(features);
  const [chosen, setChosen] = useState(() => hashQuery().get('feature') ?? '');
  // A switch that takes other features with it, asked about before it is made.
  const [asking, setAsking] = useState<{ dsp: string; feature: FeatureEntry; on: boolean }>();
  const explicit = list.items.find((item) => item.id === chosen);
  const selected = explicit ?? list.listed[0]?.[1][0];
  // The address names the chosen one, written only as the address or the choice changes, so a
  // Back straight after never finds it rewritten. An address followed, by Back or a link, opens
  // the feature it names; one naming none, as opening another DSP does, keeps the one chosen.
  const chosenNow = useRef(chosen);
  chosenNow.current = chosen;
  useEffect(() => {
    const followed = () => {
      if (parseHash(location.hash).page !== 'dsps') return;
      const feature = hashQuery().get('feature');
      if (feature) setChosen(feature);
      else if (hashQuery().has('dsp')) nameInAddress(chosenNow.current);
    };
    addEventListener('hashchange', followed);
    return () => removeEventListener('hashchange', followed);
  }, []);
  const choose = (id: string) => {
    setChosen(id);
    nameInAddress(id);
  };
  const toggle = (feature: FeatureEntry, on: boolean) => {
    const preview = previewSwitch(enabled, feature.id, on, catalog);
    // Alone, or already as asked: no question to ask.
    if (preview && !sideEffects(feature, preview, catalog).length) {
      if (preview.length) switchTo(feature, on, preview);
      return;
    }
    setAsking({ dsp: dsp.id, feature, on });
  };
  return (
    <div className="dsp-feature-tab">
      <ErrorBox message={features.error} />
      <div className={`dsp-feature-browser ${explicit ? 'chosen' : ''}`}>
        <FeatureList features={features} list={list} selected={selected} choose={choose} />
        {selected && (
          <FeaturePanel item={selected} features={features} toggle={toggle} choose={choose} />
        )}
      </div>
      {asking?.dsp === dsp.id && features.ready && (
        <FeatureSwitchDialog
          feature={asking.feature}
          on={asking.on}
          enabled={enabled}
          catalog={catalog}
          onClose={() => setAsking(undefined)}
          onConfirm={(changes) => {
            setAsking(undefined);
            switchTo(asking.feature, asking.on, changes);
          }}
        />
      )}
    </div>
  );
}
