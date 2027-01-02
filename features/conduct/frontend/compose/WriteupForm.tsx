import { useEffect, useRef, useState } from 'react';
import { flushSync } from 'react-dom';
import { ChevronLeft, Printer, Send } from 'lucide-react';
import { DateField, ErrorBox } from '../../../../core/shell/frontend/ui/index.js';
import { useAction } from '../../../../core/shell/frontend/runtime/useAction.js';
import { useUnsavedEdits } from '../../../../core/shell/frontend/runtime/useUnsavedEdits.js';
import {
  dropUnfinished,
  keepUnfinished,
} from '../../../../core/shell/frontend/runtime/unfinished.js';
import type { ConductOverview, ConductSaved, ConductWriteup } from '../../api/index.js';
import { addWriteup, changeWriteup, readWriteup, useConductContext } from '../../api/client.js';
import { NoticePaper } from '../notice/NoticePaper.js';
import { DriverPicker } from './DriverPicker.js';
import { TemplateSection } from './TemplateSection.js';
import { TierPicker } from './TierPicker.js';
import {
  type Draft,
  chooseTier,
  editDraft,
  filled,
  filledOf,
  inputOf,
  missing,
  refill,
  saysCoached,
  withCoached,
} from './draft.js';
import { keptText, readKept, type Writing } from './kept.js';

/** The earliest a writeup may be dated: the start of the year before last. */
const earliest = (today: string) => `${Number(today.slice(0, 4)) - 2}-01-01`;

/**
 * Writing up someone, or changing a writeup not yet signed: who, the category, the date and the
 * tier, with the category's wording to edit, beside the notice as it will print. A phone shows
 * one of the two at a time, by a switch, and keeps the ways to save at the foot of the screen.
 */
export function WriteupForm({
  overview,
  initial,
  editing,
  keptAs,
  supervisorName,
  cancel,
  saved,
}: {
  overview: ConductOverview;
  initial: Draft;
  editing?: ConductWriteup;
  /** Where the tab keeps a new one until it's saved or discarded. */
  keptAs?: string;
  supervisorName: string;
  cancel: () => void;
  /** Called with what a save answered, once its notice has printed when it was to print. */
  saved: (saved: ConductSaved, next: 'save' | 'print' | 'send') => void;
}) {
  const [start] = useState(initial);
  const [state, setState] = useState<Writing>(
    () =>
      (keptAs && readKept(keptAs, start)) || {
        draft: start,
        before: filledOf(start),
        filling: '',
      },
  );
  const [revision] = useState(editing?.revision);
  const { draft, filling } = state;
  const [problem, setProblem] = useState('');
  const [showing, setShowing] = useState<'write' | 'preview'>('write');
  const fields = useRef<HTMLFieldSetElement>(null);
  const category = overview.categories.find((c) => c.id === draft.category);
  const context = useConductContext(draft.person, draft.category, draft.writtenOn, editing?.id);
  const baseline = useConductContext(
    editing ? start.person : '',
    editing ? start.category : '',
    start.writtenOn,
    editing?.id,
  );
  const baselineReady = useRef(false);
  const suggestion = filled(category, context.data);
  const suggestionKey = JSON.stringify(suggestion);
  useEffect(() => {
    if (!suggestion || (editing && !baseline.data) || filling === suggestionKey) return;
    const initializing = editing && !baselineReady.current;
    const base = initializing
      ? filled(
          overview.categories.find((c) => c.id === start.category),
          baseline.data,
        )
      : undefined;
    baselineReady.current = true;
    setState((current) => {
      const before = base ?? current.before;
      if (
        initializing &&
        current.draft.person === start.person &&
        current.draft.category === start.category &&
        current.draft.writtenOn === start.writtenOn
      )
        return { ...current, before, filling: suggestionKey };
      return { ...refill(current.draft, before, suggestion), filling: suggestionKey };
    });
  }, [suggestion, suggestionKey, filling, editing, start, baseline.data, overview.categories]);
  const dirty = JSON.stringify(draft) !== JSON.stringify(start);
  const text = keptText(state, start);
  const drop = () => {
    if (keptAs) dropUnfinished(keptAs);
  };
  useEffect(() => {
    if (!keptAs) return;
    if (dirty) keepUnfinished(keptAs, text);
    else dropUnfinished(keptAs);
  }, [keptAs, dirty, text]);
  const edit = (next: Partial<Draft>) => {
    setProblem('');
    setState((current) => ({ ...current, draft: editDraft(current.draft, next) }));
  };
  // Its line joins what the section was filled with too, so wording nobody typed over still
  // follows the category.
  const coach = (include: boolean) => {
    setProblem('');
    setState(({ draft, before, ...rest }) => {
      const prior = withCoached(draft.prior, include);
      return {
        ...rest,
        draft: { ...draft, prior },
        before: draft.prior === before.prior ? { ...before, prior } : before,
      };
    });
  };
  const save = useAction(
    async (next: 'save' | 'print' | 'send') => {
      if (!context.data) {
        return;
      }
      // Only a real edit should retire an invitation or discard a paper copy.
      // Revalidate the revision the user saw before printing or opening Send.
      const result =
        editing && !dirty
          ? { writeup: await readWriteup(editing.id, revision) }
          : editing
            ? await changeWriteup(editing.id, inputOf(draft, revision))
            : await addWriteup(inputOf(draft));
      drop();
      saved(result, next);
    },
    { inline: true },
  );
  const attempt = async (next: 'save' | 'print' | 'send') => {
    const why = missing(draft);
    if (why) {
      setProblem(why);
      // The field to fix is focused below, so a phone showing the preview shows the form first.
      flushSync(() => setShowing('write'));
      const invalid =
        (!draft.person
          ? fields.current?.querySelector<HTMLElement>('[role="combobox"]')
          : !draft.category
            ? fields.current?.querySelector<HTMLElement>('select')
            : draft.tier === 'final' && draft.final === 'suspension' && !draft.suspension.trim()
              ? fields.current?.querySelector<HTMLElement>('[aria-label="Suspension length"]')
              : undefined) ??
        fields.current?.querySelector<HTMLElement>('[data-conduct-blank][data-empty]') ??
        [...(fields.current?.querySelectorAll<HTMLTextAreaElement>('textarea') ?? [])].find(
          (field) => !field.value.trim() || [...field.value].length > 4000,
        );
      (
        invalid ??
        fields.current?.querySelector<HTMLElement>(!draft.person ? '[role="combobox"]' : 'select')
      )?.focus();
      return false;
    }
    if (!context.data) return false;
    return save.run(next);
  };
  const { leave, asking } = useUnsavedEdits({
    sentence: 'This writeup has unsaved changes.',
    asksOnce: true,
    busy: save.busy,
    dirty,
    discard: drop,
    saveable: !save.busy && !missing(draft) && Boolean(context.data),
    // Saved, it opens the writeup, so leaving goes no further.
    save: async () => {
      await attempt('save');
      return false;
    },
  });

  const stood = context.data?.standing;
  const earlier = context.data?.earlier ?? [];
  const people = overview.people.filter((p) => !p.left || p.code === draft.person);
  const categories = overview.categories.filter((c) => !c.retired || c.id === draft.category);
  const person = overview.people.find((p) => p.code === draft.person);
  const content = {
    personName: person?.name ?? editing?.personName ?? '',
    supervisorName: editing?.supervisorName ?? supervisorName,
    writtenOn: draft.writtenOn,
    tier: draft.tier,
    finalKind: draft.tier === 'final' && draft.final !== 'none' ? draft.final : null,
    suspension: draft.suspension,
    statement: draft.statement,
    prior: draft.prior,
    plan: draft.plan,
  };
  return (
    <>
      <button
        type="button"
        className="conduct-back"
        disabled={save.busy}
        onClick={() => leave(cancel)}
      >
        <ChevronLeft size={15} />
        Conduct
      </button>
      <div className="page-heading">
        <h1>{editing ? 'Edit writeup' : 'New writeup'}</h1>
        <div className="heading-actions">
          <button type="button" disabled={save.busy} onClick={() => leave(cancel)}>
            Cancel
          </button>
          <div className="conduct-actions-main">
            <button
              type="button"
              disabled={save.busy || (!missing(draft) && !context.data)}
              onClick={() => void attempt('save')}
            >
              Save Only
            </button>
            <button
              type="button"
              disabled={save.busy || (!missing(draft) && !context.data)}
              onClick={() => void attempt('send')}
            >
              <Send size={16} />
              Send
            </button>
            <button
              type="button"
              disabled={save.busy || (!missing(draft) && !context.data)}
              onClick={() => void attempt('print')}
            >
              <Printer size={16} />
              Print
            </button>
          </div>
        </div>
      </div>
      <ErrorBox message={problem || save.error || context.error} />
      {context.error && (
        <button type="button" onClick={context.refresh}>
          Retry loading
        </button>
      )}
      <div className="conduct-tiers conduct-compose-switch" role="radiogroup" aria-label="Show">
        {(['write', 'preview'] as const).map((side) => (
          <button
            key={side}
            type="button"
            role="radio"
            aria-checked={showing === side}
            className={showing === side ? 'selected' : undefined}
            onClick={() => setShowing(side)}
          >
            {side === 'write' ? 'Write' : 'Preview'}
          </button>
        ))}
      </div>
      <div className="conduct-compose" data-showing={showing}>
        <fieldset ref={fields} className="conduct-fields" disabled={save.busy}>
          <div className="conduct-pair">
            <label className="conduct-field">
              <span className="conduct-label">Driver</span>
              <DriverPicker
                people={people}
                value={draft.person}
                change={(person) => edit({ person })}
              />
            </label>
            <label className="conduct-field">
              <span className="conduct-label">Category</span>
              <select value={draft.category} onChange={(e) => edit({ category: e.target.value })}>
                <option value="">Choose a category</option>
                {categories.map((c) => (
                  <option key={c.id} value={c.id}>
                    {c.name}
                  </option>
                ))}
              </select>
            </label>
          </div>
          <div className="conduct-pair">
            <div className="conduct-field">
              <span className="conduct-label" aria-hidden="true">
                Date
              </span>
              <DateField
                label="Date"
                value={draft.writtenOn}
                min={earliest(overview.today)}
                max={overview.today}
                today={overview.today}
                onChange={(writtenOn) => edit({ writtenOn })}
              />
            </div>
            <label className="conduct-field">
              <span className="conduct-label">Supervisor</span>
              <input value={content.supervisorName} disabled />
            </label>
          </div>
          <TierPicker
            tier={draft.tier}
            suggested={suggestion?.tier}
            earlier={earlier}
            atFinal={stood === 'final'}
            final={draft.final}
            suspension={draft.suspension}
            change={(choice) => {
              setProblem('');
              setState((current) => ({ ...current, draft: chooseTier(current.draft, choice) }));
            }}
          />
          <TemplateSection
            label="1. Statement of the problem"
            value={draft.statement}
            change={(statement) => edit({ statement })}
          />
          <TemplateSection
            label="2. Prior discussion or warnings"
            value={draft.prior}
            change={(prior) => edit({ prior })}
          >
            <label className="conduct-coached">
              <input
                type="checkbox"
                checked={saysCoached(draft.prior)}
                onChange={(e) => coach(e.target.checked)}
              />
              Last coached
            </label>
          </TemplateSection>
          <TemplateSection
            label="3. Corrective action"
            value={draft.plan}
            change={(plan) => edit({ plan })}
          />
        </fieldset>
        <NoticePaper content={content} marked preview />
      </div>
      {asking}
    </>
  );
}
