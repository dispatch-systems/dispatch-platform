import type {
  ConductCategory,
  ConductContext,
  ConductTier,
  ConductWriteup,
  WriteupInput,
} from '../../api/index.js';
import { blank, coachedLine, investigationLine, priorLine, suggestedTier } from '../tiers.js';
import type { FinalChoice } from './TierPicker.js';

// A writeup as it's being written, and how choosing who it's for and its category fills it.

export type Draft = {
  person: string;
  category: string;
  writtenOn: string;
  tier: ConductTier;
  final: FinalChoice;
  suspension: string;
  statement: string;
  prior: string;
  plan: string;
  /** Whitespace replaced by the automatic sentence, restored when the choice changes. */
  planTrailingSpace?: string;
};

/** What choosing a person and a category fills in. */
export type Filled = Pick<Draft, 'tier' | 'statement' | 'prior' | 'plan'>;

export const emptyDraft = (today: string, person = ''): Draft => ({
  person,
  category: '',
  writtenOn: today,
  tier: 'verbal',
  final: 'none',
  suspension: '',
  statement: '',
  prior: '',
  plan: '',
});

export const draftOf = (writeup: ConductWriteup): Draft => ({
  person: writeup.person,
  category: writeup.categoryId,
  writtenOn: writeup.writtenOn,
  tier: writeup.tier,
  final: writeup.finalKind ?? 'none',
  suspension: writeup.suspension ?? '',
  statement: writeup.statement,
  prior: writeup.prior,
  plan: writeup.plan,
  planTrailingSpace:
    writeup.investigationAdded &&
    writeup.finalKind === 'investigation' &&
    writeup.plan.includes(investigationLine)
      ? ''
      : undefined,
});

const investigating = (draft: Draft) => draft.tier === 'final' && draft.final === 'investigation';

/** Once the writer removes or rewrites the sentence, pasting the same words is a manual edit. */
export function editDraft(draft: Draft, change: Partial<Draft>): Draft {
  const next = { ...draft, ...change };
  if (change.plan !== undefined && !change.plan.includes(investigationLine))
    next.planTrailingSpace = undefined;
  return next;
}

function appendInvestigation(plan: string) {
  const text = plan.trimEnd();
  return {
    plan: text ? `${text} ${investigationLine}` : investigationLine,
    planTrailingSpace: plan.slice(text.length),
  };
}

function originalPlan({ plan, planTrailingSpace }: Draft) {
  if (planTrailingSpace === undefined) return plan;
  const spaced = ` ${investigationLine}`;
  return plan.replace(plan.includes(spaced) ? spaced : investigationLine, planTrailingSpace);
}

/** Changing the tier or refilling the category can start or end an investigation. Leave
 * the wording editable, including the sentence itself, until the selection changes. */
export function chooseTier(
  draft: Draft,
  choice: Partial<Pick<Draft, 'tier' | 'final' | 'suspension'>>,
  template?: string,
): Draft {
  const next = { ...draft, ...choice };
  if (template === undefined && investigating(next) === investigating(draft)) return next;
  const plan = template ?? originalPlan(draft);
  if (!investigating(next) || plan.includes(investigationLine))
    return { ...next, plan, planTrailingSpace: undefined };
  return { ...next, ...appendInvestigation(plan) };
}

/**
 * What a writeup for `person` in `category` starts as: the tier above where they stand in it,
 * and the category's wording, its prior discussion naming their writeups in it since their
 * record there was last clean. For `editing`, where they stood just before it.
 */
export function filled(
  kind: ConductCategory | undefined,
  context: ConductContext | undefined,
): Filled | undefined {
  if (!kind || !context) return undefined;
  const line = priorLine(kind.name, context.earlier);
  return {
    tier: suggestedTier(context.standing ?? undefined, kind.startTier),
    statement: kind.statement,
    prior: line ? `${kind.prior}\n${line}` : kind.prior,
    plan: kind.plan,
  };
}
/** The parts of `draft` choosing a person and a category fills. */
export const filledOf = ({ tier, statement, prior, plan }: Draft): Filled => ({
  tier,
  statement,
  prior,
  plan,
});

/**
 * `draft` filled as `next` says, keeping each part someone changed since it was `before`; and
 * what each part was filled with now, to tell a later change by.
 */
export function refill(
  draft: Draft,
  before: Filled,
  next: Filled | undefined,
): { draft: Draft; before: Filled } {
  if (!next) return { draft, before };
  const original =
    draft.planTrailingSpace === undefined ? before.plan : appendInvestigation(before.plan).plan;
  const untouched = (key: keyof Filled) => draft[key] === (key === 'plan' ? original : before[key]);
  const pick = <K extends keyof Filled>(key: K) => (untouched(key) ? next[key] : draft[key]);
  const base = <K extends keyof Filled>(key: K) => (untouched(key) ? next[key] : before[key]);
  // Refreshing the same wording must not put back a sentence the writer removed.
  const template = untouched('plan') && next.plan !== before.plan ? next.plan : undefined;
  return {
    draft: {
      ...chooseTier(draft, { tier: pick('tier') }, template),
      statement: pick('statement'),
      prior: pick('prior'),
    },
    before: {
      tier: base('tier'),
      statement: base('statement'),
      prior: base('prior'),
      plan: base('plan'),
    },
  };
}

/** The line on when the person was last coached, its date filled or still a blank. */
const coached = new RegExp(`(^|\\n)${coachedLine.slice(0, coachedLine.indexOf('['))}[^\\n]*`);

/** Whether `prior` says when its person was last coached. */
export const saysCoached = (prior: string) => coached.test(prior);

/** `prior` ending with the line on when its person was last coached, or without it. */
export function withCoached(prior: string, include: boolean) {
  const without = prior.replace(coached, '').replace(/^\n/, '');
  if (!include) return without;
  return without ? `${without}\n${coachedLine}` : coachedLine;
}

/** Why `draft` can't be saved yet, if it can't. */
export function missing(draft: Draft): string | undefined {
  if (!draft.person) return 'Choose who this writeup is for.';
  if (!draft.category) return 'Choose a category.';
  if (draft.tier === 'final' && draft.final === 'suspension' && !draft.suspension.trim())
    return 'Enter how long the suspension is.';
  const sections = [draft.statement, draft.prior, draft.plan];
  if (sections.some((text) => [...text].length > 4000))
    return 'Each section can contain up to 4,000 characters.';
  if (sections.some((text) => !text.trim())) return 'Fill in every section.';
  if (sections.some((text) => text.match(blank))) return 'Fill in the blanks marked in yellow.';
  return undefined;
}

/** `draft` as the server takes it. */
export const inputOf = (draft: Draft, revision?: number): WriteupInput => {
  const final = draft.tier === 'final' && draft.final !== 'none' ? draft.final : null;
  return {
    person: draft.person,
    category: draft.category,
    tier: draft.tier,
    finalKind: final,
    suspension: final === 'suspension' ? draft.suspension.trim() : null,
    writtenOn: draft.writtenOn,
    statement: draft.statement,
    prior: draft.prior,
    plan: draft.plan,
    investigationAdded:
      final === 'investigation' &&
      draft.planTrailingSpace !== undefined &&
      draft.plan.includes(investigationLine),
    ...(revision === undefined ? {} : { revision }),
  };
};
