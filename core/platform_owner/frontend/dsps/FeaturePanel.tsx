import type { ReactNode } from 'react';
import { ChevronLeft, ChevronRight } from 'lucide-react';
import type { Visibility } from '../../api/index.js';
import {
  featureLabel,
  subsOf,
  type ConnectionEntry,
  type FeatureEntry,
  type PageEntry,
} from '../../../shell/frontend/runtime/features.js';
import { Badge } from '../../../shell/frontend/ui/index.js';
import { switchLabel } from './switches.js';
import { reach, sights, type FeatureSwitches, type Item } from './useFeatureSwitches.js';

type Choose = (id: string) => void;
type Toggle = (feature: FeatureEntry, on: boolean) => void;

// The connections `feature` can use, any one of each kind it needs.
const suppliers = (feature: FeatureEntry, catalog: readonly FeatureEntry[]) =>
  catalog.filter(
    (f): f is ConnectionEntry =>
      f.kind === 'connection' && feature.requires.some((c) => f.provides.includes(c)),
  );

function Switch({
  feature,
  features,
  toggle,
  locked = false,
}: {
  feature: FeatureEntry | Extract<Item, { kind: 'support' }>;
  features: FeatureSwitches;
  toggle: Toggle;
  locked?: boolean;
}) {
  if (feature.kind === 'support')
    return (
      <input
        type="checkbox"
        role="switch"
        aria-label="AI Support"
        title="The AI Support button in the DSP's account menu"
        checked={features.isOn(feature)}
        onChange={(event) => features.showSupport(event.target.checked)}
      />
    );
  return (
    <input
      type="checkbox"
      role="switch"
      aria-label={switchLabel(feature)}
      title={feature.mandatory ? 'Every DSP has it' : undefined}
      checked={features.has(feature)}
      disabled={!features.ready || locked || Boolean(feature.mandatory)}
      onChange={(event) => toggle(feature, event.target.checked)}
    />
  );
}

// A row that opens another feature's panel.
function LinkRow({
  id,
  label,
  choose,
  children,
}: {
  id: string;
  label: string;
  choose: Choose;
  children: ReactNode;
}) {
  return (
    <li>
      <button className="dsp-feature-row" onClick={() => choose(id)}>
        <strong>{label}</strong>
        {children}
        <ChevronRight size={16} aria-hidden="true" />
      </button>
    </li>
  );
}

function Sight({ page, features }: { page: PageEntry; features: FeatureSwitches }) {
  const sight = features.reaches(page);
  return (
    <div className="dsp-sight" role="radiogroup" aria-label={`Who sees ${switchLabel(page)}`}>
      {sights.map(([to, label]) => (
        <button
          key={to}
          data-sight={to}
          role="radio"
          aria-checked={sight === to}
          disabled={!features.ready}
          onClick={() => {
            if (sight !== to) features.see(page, to);
          }}
        >
          {label}
        </button>
      ))}
    </div>
  );
}

// A feature's parts, each with its switch and who sees it, which reaches no further than the
// feature does.
function Parts({
  page,
  features,
  toggle,
}: {
  page: PageEntry;
  features: FeatureSwitches;
  toggle: Toggle;
}) {
  const { catalog, ready, has, reaches, see } = features;
  const widest = reach(reaches(page));
  return (
    <ul className="dsp-feature-rows" aria-label={`${page.label}'s parts`}>
      {subsOf(page.id, catalog).map((part) => {
        const sight = reaches(part);
        const needs = suppliers(part, catalog).map((f) => f.label);
        return (
          <li key={part.id} className={`dsp-feature-row ${has(part) ? '' : 'off'}`}>
            <Switch feature={part} features={features} toggle={toggle} locked={!has(page)} />
            <strong>{part.label}</strong>
            {needs.length > 0 && <small>Needs {needs.join(' or ')}</small>}
            {!part.mandatory && (
              <select
                aria-label={`Who sees ${switchLabel(part)}`}
                data-sight={sight}
                value={sight}
                disabled={!ready || widest === sights.length - 1}
                onChange={(event) => see(part, event.target.value as Visibility)}
              >
                {sights.map(([to, label], index) => (
                  <option key={to} value={to} disabled={index < widest}>
                    {label}
                  </option>
                ))}
              </select>
            )}
          </li>
        );
      })}
    </ul>
  );
}

function ConnectionDetails({
  connection,
  features: { catalog, has },
  choose,
}: {
  connection: ConnectionEntry;
  features: FeatureSwitches;
  choose: Choose;
}) {
  return (
    <>
      <h4 className="dsp-group">Used by</h4>
      <ul className="dsp-feature-rows">
        {catalog
          .filter((f) => f.kind !== 'connection' && suppliers(f, catalog).includes(connection))
          .map((f) => {
            const id = f.kind === 'sub' ? f.page : f.id;
            return (
              <LinkRow key={id} id={id} label={featureLabel(f.id, catalog)} choose={choose}>
                <small>{has(f) ? 'On' : 'Off'}</small>
              </LinkRow>
            );
          })}
      </ul>
    </>
  );
}

function PageDetails({
  page,
  features,
  toggle,
  choose,
}: {
  page: PageEntry;
  features: FeatureSwitches;
  toggle: Toggle;
  choose: Choose;
}) {
  const { catalog, has, connection } = features;
  const needs = suppliers(page, catalog);
  return (
    <>
      {!page.mandatory && (
        <>
          <h4 className="dsp-group">Who sees it</h4>
          <Sight page={page} features={features} />
        </>
      )}
      {subsOf(page.id, catalog).length > 0 && (
        <>
          <h4 className="dsp-group">Parts</h4>
          <Parts page={page} features={features} toggle={toggle} />
        </>
      )}
      {needs.length > 0 && (
        <>
          <h4 className="dsp-group">Needs</h4>
          <ul className="dsp-feature-rows">
            {needs.map((f) => (
              <LinkRow key={f.id} id={f.id} label={f.label} choose={choose}>
                {has(f) ? <Badge value={connection(f)} /> : <small>Off</small>}
              </LinkRow>
            ))}
          </ul>
        </>
      )}
    </>
  );
}

/**
 * The chosen feature: its switch and, for an optional one, who sees it: the DSP's members, its
 * beta testers alone, or none of them while it keeps running, as the Platform Owner view still
 * shows it. Under it, its parts, each with its own switch and who sees it. A part reaches no more
 * people than its feature: its choice shows the fewer of the two, and the wider choices wait, the
 * part's own kept, until the feature reaches further again. A part can't be switched while its
 * feature is off, and shows off; switching the feature back on brings each part back as it was.
 * Then the connections it needs. A connection's panel lists what uses it. AI Support's switch
 * hides only its button from the DSP's members; the platform owner keeps it.
 */
export function FeaturePanel({
  item,
  features,
  toggle,
  choose,
}: {
  item: Item;
  features: FeatureSwitches;
  toggle: Toggle;
  choose: Choose;
}) {
  const on = features.isOn(item);
  return (
    <section className="dsp-feature-panel" aria-label={item.label}>
      <button className="text-button dsp-features-back" onClick={() => choose('')}>
        <ChevronLeft size={16} />
        All features
      </button>
      <div className="dsp-feature-head">
        <h3>{item.label}</h3>
        {item.kind === 'connection' && on && <Badge value={features.connection(item)} />}
        <label className="dsp-feature-switch">
          {on ? 'On' : 'Off'}
          <Switch feature={item} features={features} toggle={toggle} />
        </label>
      </div>
      {item.kind === 'connection' && (
        <ConnectionDetails connection={item} features={features} choose={choose} />
      )}
      {item.kind === 'page' && (
        <PageDetails page={item} features={features} toggle={toggle} choose={choose} />
      )}
    </section>
  );
}
