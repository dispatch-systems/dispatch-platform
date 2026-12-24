import { useEffect, useState } from 'react';
import { ApiError } from './api.js';
import { useAction } from './useAction.js';
import { useUnsavedEdits } from './useUnsavedEdits.js';

// A schedule's rules as a page edits them: together, against the schedule they were read from,
// saved or discarded together. Each page keeps its rules' fields, its requests and its words.

type Schedule<Kept, Revision> = { rules: Kept[]; revision: Revision };

const same = (a: { key: string }[], b: { key: string }[]) => {
  const rules = (drafts: { key: string }[]) =>
    JSON.stringify(drafts.map(({ key: _key, ...rule }) => rule));
  return rules(a) === rules(b);
};

/** The edits of the schedule `read`, and asking about them before its page moves on. */
export function useScheduleEdits<Kept, Rule, Draft extends { key: string }, Revision>({
  read,
  newer,
  draftsOf,
  finished,
  save,
  refusal,
  refresh,
  sentence,
}: {
  /** The schedule as last read. */
  read: Schedule<Kept, Revision>;
  /** Whether what is read is newer than what the edits are made against, by their revisions. */
  newer: (read: Revision, held: Revision) => boolean;
  /** The rules as they're edited, each by a key that lasts. */
  draftsOf: (rules: Kept[]) => Draft[];
  /** A rule as it's saved, if it's whole. */
  finished: (draft: Draft) => Rule | undefined;
  /** Saves the rules against `revision`, answering the schedule as it is then. */
  save: (rules: Rule[], revision: Revision) => Promise<Schedule<Kept, Revision>>;
  /** The code of a save refused as another session changed the schedule first. */
  refusal: string;
  /** Reads the schedule again. */
  refresh: () => void;
  /** What the question before leaving says. */
  sentence: string;
}) {
  const heldFrom = ({ rules, revision }: Schedule<Kept, Revision>) => ({
    drafts: draftsOf(rules),
    revision,
  });
  // The rules the edits are made against, and the revision they're saved against.
  const [held, setHeld] = useState(() => heldFrom(read));
  const [drafts, setDrafts] = useState(held.drafts);
  const [open, setOpen] = useState<string | null>(null);
  const [stale, setStale] = useState(false);
  const dirty = !same(drafts, held.drafts);
  const rules = drafts.map(finished);
  const whole = rules.every(Boolean);
  const hold = (schedule: Schedule<Kept, Revision>) => {
    const fresh = heldFrom(schedule);
    setHeld(fresh);
    setDrafts(fresh.drafts);
    setStale(false);
  };

  const saving = useAction(
    async () => {
      try {
        hold(
          await save(
            rules.map((rule) => rule!),
            held.revision,
          ),
        );
        setOpen(null);
      } catch (cause) {
        // Saved since by another session: read as it is now, to reload the edits from.
        if (cause instanceof ApiError && cause.code === refusal) {
          setStale(true);
          refresh();
        }
        throw cause;
      }
    },
    { success: 'Schedule saved', inline: true },
  );
  // A newer read replaces the rules unless they're being edited, an older one never.
  useEffect(() => {
    if (dirty || !newer(read.revision, held.revision)) return;
    hold(read);
    saving.clear();
  });
  const { leave, asking } = useUnsavedEdits({
    sentence,
    busy: saving.busy,
    dirty,
    saveable: whole && !stale,
    save: () => saving.run(),
  });

  return {
    drafts,
    /** Each draft as it would be saved, those not whole yet left undefined. */
    rules,
    whole,
    dirty,
    /** Whether a save was refused, so the edits can only be dropped. */
    stale,
    /** The revision the edits are saved against. */
    revision: held.revision,
    /** Carries the edits on from `revision`, which left the rules as they were. */
    carryOn: (revision: Revision) => setHeld((before) => ({ ...before, revision })),
    /** The rule open to edit, by its key. */
    open,
    toggle: (key: string) => setOpen(open === key ? null : key),
    add: (draft: Draft) => {
      setDrafts((before) => [...before, draft]);
      setOpen(draft.key);
    },
    change: (next: Draft) =>
      setDrafts((before) => before.map((each) => (each.key === next.key ? next : each))),
    remove: (key: string) => setDrafts((before) => before.filter((each) => each.key !== key)),
    /** Drops the edits, for the rules they were made against or a newer read of them. */
    discard: () => {
      setDrafts(held.drafts);
      setOpen(null);
      setStale(false);
      saving.clear();
    },
    saving,
    leave,
    asking,
  };
}

/** What `preview` answers of the rules, once each is whole, a moment after the last edit. */
export function useSchedulePreview<Id, Rule, Preview>(
  id: Id,
  rules: (Rule | undefined)[],
  preview: (id: Id, rules: Rule[], signal: AbortSignal) => Promise<Preview>,
) {
  const [previewed, setPreviewed] = useState<Preview>();
  const asked = rules.length && rules.every(Boolean) ? JSON.stringify(rules) : '';
  useEffect(() => {
    setPreviewed(undefined);
    if (!asked) return;
    const controller = new AbortController();
    const timer = setTimeout(() => {
      preview(id, JSON.parse(asked) as Rule[], controller.signal)
        .then((answer) => setPreviewed(answer))
        .catch(() => undefined);
    }, 250);
    return () => {
      clearTimeout(timer);
      controller.abort();
    };
  }, [id, asked, preview]);
  return previewed;
}
