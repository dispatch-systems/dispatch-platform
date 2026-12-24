import { Badge, Empty, SearchInput } from '../../../shell/frontend/ui/index.js';
import { filters, type FeatureFilter } from './useFeatureFilter.js';
import type { FeatureSwitches, Item } from './useFeatureSwitches.js';

// What a row says of its feature beside its name.
function note(item: Item, { isOn, reaches, connection }: FeatureSwitches) {
  if (item.kind === 'support') return isOn(item) ? 'On' : 'Off';
  if (item.mandatory) return '';
  if (!isOn(item)) return 'Off';
  if (item.kind === 'connection') return <Badge value={connection(item)} />;
  return { shown: 'On', beta: 'Beta', hidden: 'Hidden' }[reaches(item)];
}

/** The features left by the search and the filter above them, in their groups. */
export function FeatureList({
  features,
  list,
  selected,
  choose,
}: {
  features: FeatureSwitches;
  list: FeatureFilter;
  selected: Item | undefined;
  choose: (id: string) => void;
}) {
  const { isOn, reaches } = features;
  return (
    <nav className="dsp-feature-list-pane" aria-label="Features">
      <SearchInput
        label="Search features"
        placeholder="Search features"
        value={list.query}
        onChange={list.setQuery}
      />
      <div className="dsp-feature-filters" role="group" aria-label="Show">
        {filters.map(([to, label]) => (
          <button key={to} aria-pressed={list.filter === to} onClick={() => list.setFilter(to)}>
            {label} <i>{list.count(to)}</i>
          </button>
        ))}
      </div>
      {list.listed.length ? (
        list.listed.map(([name, members]) => (
          <div key={name} className="dsp-feature-items" role="group" aria-label={name}>
            <h3 className="dsp-group">{name}</h3>
            {members.map((item) => (
              <button
                key={item.id}
                className={`dsp-feature-item ${isOn(item) ? '' : 'off'}`}
                aria-current={item === selected ? 'true' : undefined}
                onClick={() => choose(item.id)}
              >
                <i aria-hidden="true" />
                <span>{item.label}</span>
                <small data-sight={item.kind === 'page' && isOn(item) ? reaches(item) : undefined}>
                  {note(item, features)}
                </small>
              </button>
            ))}
          </div>
        ))
      ) : (
        <Empty title="No features found" />
      )}
    </nav>
  );
}
