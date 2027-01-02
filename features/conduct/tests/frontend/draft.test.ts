import test from 'node:test';
import assert from 'node:assert/strict';
import type { ConductWriteupRow, ConductContext } from '../../api/index.js';
import {
  chooseTier,
  draftOf,
  editDraft,
  emptyDraft,
  filled,
  filledOf,
  inputOf,
  missing,
  refill,
  saysCoached,
  withCoached,
} from '../../frontend/compose/draft.js';

const writeup = (
  id: string,
  tier: ConductWriteupRow['tier'],
  writtenOn: string,
  categoryId = 'tardies',
): ConductWriteupRow => ({
  id,
  person: 'ana',
  personName: 'Ana Diaz',
  categoryId,
  tier,
  finalKind: null,
  suspension: null,
  writtenOn,
  supervisorName: 'Casey Supervisor',
  supervisor: null,
  signedOn: writtenOn,
  refusedOn: null,
  electronic: false,
  signedByName: 'Casey Supervisor',
  signedBy: null,
  hasCopy: false,
  revision: 2,
});

const category = (id: string, name: string, startTier: ConductWriteupRow['tier']) => ({
  id,
  name,
  startTier,
  stepDown: null,
  statement: `${name} statement on [date].`,
  prior: `${name} prior.`,
  plan: `${name} plan.`,
  revision: 1,
  retired: false,
});

const context: ConductContext = {
  standing: 'written',
  earlier: [writeup('w1', 'verbal', '2026-08-09'), writeup('w2', 'written', '2026-08-23')],
};
const overview = {
  today: '2026-11-08',
  categories: [
    category('tardies', 'Excessive Tardies', 'verbal'),
    category('damage', 'Vehicle Damage', 'final'),
  ],
  people: [{ code: 'ana', name: 'Ana Diaz', photo: null, left: false }],
  // The newest first. Ana's Final from last year had stepped down to a clean record by her
  // Verbal, and her Vehicle Damage writeup has since.
  writeups: [
    writeup('w2', 'written', '2026-08-23'),
    writeup('w1', 'verbal', '2026-08-09'),
    writeup('d0', 'final', '2025-09-01', 'damage'),
    writeup('w0', 'final', '2025-06-01'),
  ],
  standings: [
    {
      person: 'ana',
      categoryId: 'tardies',
      tier: 'written',
      latestId: 'w2',
      latestOn: '2026-08-23',
      stepsDownOn: '2027-02-23',
      stepsDownTo: 'verbal',
    },
  ],
  stoodBefore: { w2: 'verbal' },
};

test('choosing someone and a category suggests the tier above where they stand and names their writeups since their record was clean', () => {
  assert.deepEqual(filled(overview.categories[0], context), {
    tier: 'final',
    statement: 'Excessive Tardies statement on [date].',
    prior:
      'Excessive Tardies prior.\nPrevious writeups for Excessive Tardies: Verbal Warning 8/9/2026, Written Warning 8/23/2026.',
    plan: 'Excessive Tardies plan.',
  });
  // Editing a writeup looks from where they stood just before it.
  assert.equal(
    filled(overview.categories[0], { standing: 'verbal', earlier: [overview.writeups[1]!] })?.tier,
    'written',
  );
  // A clean record starts where the category does, naming nothing before.
  assert.deepEqual(filled(overview.categories[1], { standing: null, earlier: [] }), {
    tier: 'final',
    statement: 'Vehicle Damage statement on [date].',
    prior: 'Vehicle Damage prior.',
    plan: 'Vehicle Damage plan.',
  });
});

test('choosing again refills only what nobody changed since it was filled', () => {
  const start = emptyDraft(overview.today, 'ana');
  const first = refill(
    { ...start, category: 'tardies' },
    filledOf(start),
    filled(overview.categories[0], context),
  );
  assert.equal(first.draft.tier, 'final');
  const typed = { ...first.draft, statement: 'DA was late on 10/30.', tier: 'written' as const };
  const again = refill(
    { ...typed, category: 'damage' },
    first.before,
    filled(overview.categories[1], { standing: null, earlier: [] }),
  );
  assert.equal(again.draft.statement, 'DA was late on 10/30.');
  assert.equal(again.draft.tier, 'written');
  assert.equal(again.draft.plan, 'Vehicle Damage plan.');
  assert.equal(again.draft.prior, 'Vehicle Damage prior.');
});

test('a section above the server limit is rejected before saving', () => {
  const draft = {
    ...emptyDraft('2026-11-08', 'ana'),
    category: 'tardies',
    statement: 'x'.repeat(4001),
    prior: 'Discussed.',
    plan: 'Arrive on time.',
  };
  assert.equal(missing(draft), 'Each section can contain up to 4,000 characters.');
  assert.equal(missing({ ...draft, statement: 'x'.repeat(4000) }), undefined);
});

const investigation =
  'DA is pending further investigation including termination for engaging in behavior that violates the companies rules of conduct and discipline policy and the companies workplace safety policy.';

test('a pending Final ends corrective action with one editable sentence, including on save', () => {
  const plan = 'Report to dispatch.\nReview the policy before the next route.';
  const start = { ...emptyDraft(overview.today), plan, tier: 'final' as const };
  const pending = chooseTier(start, { final: 'investigation' });
  assert.equal(inputOf(pending).plan, `${plan} ${investigation}`);
  const spaced = { ...start, plan: plan + ' \n\n' };
  const sameParagraph = chooseTier(spaced, { final: 'investigation' });
  assert.equal(sameParagraph.plan, `${plan} ${investigation}`);
  assert.equal(chooseTier(sameParagraph, { final: 'none' }).plan, spaced.plan);
  const revised = editDraft(pending, { plan: 'Meet tomorrow. ' + pending.plan });
  const written = chooseTier(revised, { tier: 'written' });
  assert.equal(written.plan, 'Meet tomorrow. ' + plan);
  assert.equal(chooseTier(written, { tier: 'final' }).plan, revised.plan);
  const edited = editDraft(pending, {
    plan: pending.plan.replace('including termination', 'until Friday'),
  });
  assert.equal(inputOf(edited).investigationAdded, false);
  assert.equal(chooseTier(edited, { final: 'suspension' }).plan, edited.plan);
  const alreadyThere = chooseTier({ ...start, plan: pending.plan }, { final: 'investigation' });
  assert.equal(alreadyThere.plan, pending.plan);
  assert.equal(chooseTier(alreadyThere, { final: 'none' }).plan, pending.plan);
});

test('a pending sentence follows untouched category wording and suggested tier changes', () => {
  const start = { ...emptyDraft(overview.today), ...filled(overview.categories[0], context) };
  const pending = chooseTier(start, { final: 'investigation' });
  assert.equal(pending.plan, `Excessive Tardies plan. ${investigation}`);
  const removed = editDraft(pending, { plan: start.plan });
  const refreshed = refill(removed, filledOf(start), { ...filledOf(start), prior: 'Discussed.' });
  assert.equal(refreshed.draft.plan, start.plan);
  const next = refill(pending, filledOf(start), filled(overview.categories[1], context));
  assert.equal(next.draft.plan, `Vehicle Damage plan. ${investigation}`);
  const lower = refill(
    next.draft,
    next.before,
    filled(overview.categories[0], { standing: 'verbal', earlier: [] }),
  );
  assert.equal(lower.draft.plan, 'Excessive Tardies plan.');
});

test('a Final chosen before the category stays pending as the form fills in', () => {
  const start = emptyDraft(overview.today);
  const pending = chooseTier(start, { tier: 'final', final: 'investigation' });
  assert.equal(pending.plan, investigation);
  const first = refill(
    pending,
    filledOf(start),
    filled(overview.categories[0], { standing: null, earlier: [] }),
  );
  assert.equal(first.draft.plan, `Excessive Tardies plan. ${investigation}`);
});

test('reopening identical pending Finals removes only the sentence added by the form', () => {
  const saved = {
    ...writeup('w3', 'final', overview.today),
    signedOn: null,
    finalKind: 'investigation' as const,
    investigationAdded: false,
    statement: 'DA was late.',
    prior: 'Discussed.',
    plan: 'Arrive on time.',
  };
  assert.equal(draftOf(saved).plan, saved.plan);
  const start = draftOf({ ...saved, finalKind: null });
  const pending = chooseTier(start, { final: 'investigation' });
  const justAdded = draftOf({ ...saved, ...inputOf(pending) });
  assert.equal(chooseTier(justAdded, { final: 'none' }).plan, saved.plan);
  const automatic = inputOf(editDraft(pending, { plan: pending.plan + ' Meet Friday.' }));
  const plan = `${saved.plan} ${investigation} Meet Friday.`;
  const manual = inputOf(chooseTier({ ...start, plan }, { final: 'investigation' }));
  assert.equal(automatic.plan, plan);
  assert.equal(manual.plan, plan);
  const reopened = draftOf({ ...saved, ...automatic });
  assert.equal(chooseTier(reopened, { final: 'suspension' }).plan, 'Arrive on time. Meet Friday.');
  const typed = draftOf({ ...saved, ...manual });
  assert.equal(chooseTier(typed, { final: 'suspension' }).plan, plan);
  const cleared = editDraft(pending, { plan: '' });
  const pasted = editDraft(cleared, { plan });
  const replaced = draftOf({ ...saved, ...inputOf(pasted) });
  assert.equal(chooseTier(replaced, { final: 'suspension' }).plan, plan);
});

test('Last coached adds its line with the date to fill, and takes it out once filled', () => {
  const added = withCoached('Discussed at stand up.', true);
  assert.equal(added, 'Discussed at stand up.\nDA was last coached on [date].');
  assert.equal(withCoached(added, true), added);
  const draft = {
    ...emptyDraft('2026-11-08', 'ana'),
    category: 'tardies',
    statement: 'DA was late.',
    prior: added,
    plan: 'Arrive on time.',
  };
  assert.equal(missing(draft), 'Fill in the blanks marked in yellow.');
  const dated = added.replace('[date]', '11/1/2026');
  assert.equal(missing({ ...draft, prior: dated }), undefined);
  assert(saysCoached(dated));
  assert.equal(withCoached(dated, false), 'Discussed at stand up.');
  assert(!saysCoached('Discussed at stand up.'));
});
