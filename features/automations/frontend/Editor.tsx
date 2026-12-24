import { useEffect, useRef, useState, type ReactNode } from 'react';
import { RunNow } from './RunNow.js';
import { EmployeeTest, SendTest } from './SendTest.js';
import { Progress, Summary, steps, type Page } from './Setup.js';
import { RecipientList } from './Review.js';
import { DeliveryStep, DriversStep, MessageStep, ReviewStep, ScheduleStep } from './Steps.js';
import { changed, inputOf, missing, openDraft, type Change } from './draft.js';
import { recipients } from './recipients.js';

import { useAction } from '../../../core/shell/frontend/runtime/useAction.js';
import { useLeaveGuard, type Leave } from '../../../core/shell/frontend/runtime/leave.js';
import { useSaveChanges } from '../../../core/shell/frontend/runtime/useSaveChanges.js';
import { useSettled } from '../../../core/shell/frontend/runtime/useSettled.js';
import { ConfirmDialog } from '../../../core/shell/frontend/ui/index.js';
import { addAutomation, deleteAutomation, saveAutomation, usePreview } from '../api/client.js';
import type { Automation, AutomationsOverview, Template } from '../api/index.js';

/** Creation and quick edits share a draft. Moving between sections never saves it. */
export function Editor({
  template,
  automation,
  overview,
  heading,
  refreshOverview,
  onDone,
  onRun,
}: {
  template: Template;
  automation?: Automation;
  overview: AutomationsOverview;
  heading: (actions: ReactNode) => ReactNode;
  refreshOverview: () => void;
  onDone: () => void;
  onRun: (id: string) => void;
}) {
  const weekly = template.covers !== 'tomorrow';
  const [opened] = useState(() => openDraft(template, automation, overview));
  const [draft, setDraft] = useState(opened);
  const change: Change = (patch) => setDraft((now) => ({ ...now, ...patch }));
  const step = { draft, change };
  const { manual, options } = draft;
  const value = inputOf(draft);
  const { message: written, sendAt } = value;
  const [deleting, setDeleting] = useState(false);
  const settled = useSettled(written, 300);
  const { data, stale, error, refresh } = usePreview(
    settled,
    draft.backups,
    template.id,
    options.names,
    options.daysOff,
    draft.enabled ? sendAt : '',
    options.weekday,
    automation?.id,
  );
  // The last answer stays on screen until the next one is read, but only that one lets it save.
  const preview = error ? undefined : (data ?? stale);
  const current = Boolean(preview && data && settled === written);
  const needs = missing(draft, overview);
  const saveable = !needs.message && !needs.sender;
  // Once saved or discarded, nothing is left to ask about, however the page then moves.
  const released = useRef(false);
  // A move asked for while a save is on its way waits for it, and goes on in place of the list.
  const held = useRef<(() => void) | null>(null);
  const goOn = (then: () => void) => (held.current ?? then)();
  const save = useAction(async () => {
    try {
      await (automation ? saveAutomation(automation.id, value) : addAutomation(template.id, value));
    } catch (failure) {
      held.current = null;
      throw failure;
    }
    released.current = true;
    refreshOverview();
  });
  const root = useRef<HTMLDivElement>(null);
  // Off while it saves, the Save button loses focus, and has it back unless it has gone elsewhere.
  // A press on the stage meanwhile leaves it on the editor itself.
  const saver = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    const focused = document.activeElement;
    if (!save.busy && (focused === document.body || focused === root.current))
      saver.current?.focus();
  }, [save.busy]);
  // Changes leave only through Save or Discard; closing the tab drops them silently.
  const dirty = changed(draft, opened);
  const { leave, asking } = useSaveChanges({
    sentence: 'This automation has unsaved changes.',
    dirty,
    saveable,
    save: save.run,
  });
  const guard = useRef<Leave | null>(null);
  useEffect(() => {
    guard.current = (then) => {
      if (released.current) then();
      else if (save.busy) held.current = then;
      else if (!dirty) then();
      else
        leave(() => {
          released.current = true;
          goOn(then);
        });
    };
  });
  useLeaveGuard(guard);
  const remove = useAction(async () => {
    if (automation) await deleteAutomation(automation.id);
    released.current = true;
    refreshOverview();
    onDone();
  });
  const [page, setPage] = useState<Page>(automation ? 'Summary' : 'Schedule');
  const [returnTo, setReturnTo] = useState<Page>('Summary');
  const go = (next: Page) => {
    if (next === 'Drivers') setReturnTo(page);
    // A phone may have gone offline since setup started.
    if (next === 'Review') {
      refreshOverview();
      refresh();
    }
    setPage(next);
    root.current?.focus();
  };
  const reading = {
    preview,
    error,
    retry: refresh,
    rows: recipients(preview?.people ?? [], options, overview),
  };
  const index = steps.findIndex((s) => s === page);
  const next = steps[index + 1];
  function advance() {
    if (page === 'Drivers') go(returnTo);
    else if (page === 'Summary') go('Review');
    else if (automation) go('Summary');
    else if (next) go(next);
  }
  const previous = steps[index - 1];
  const review = page === 'Review';
  const summary = page === 'Summary';
  const [testCode, setTestCode] = useState<string>();
  const tested = { ...value, template: template.id, id: automation?.id };
  const test = <SendTest draft={tested} overview={overview} />;
  const editing = !!automation && !summary && !review && page !== 'Drivers';

  return (
    <div
      className={'automations-editor' + (review ? ' automations-wide' : '')}
      ref={root}
      tabIndex={-1}
    >
      {testCode && (
        <EmployeeTest
          draft={tested}
          overview={overview}
          initial={testCode}
          close={() => setTestCode(undefined)}
        />
      )}
      {heading(
        <>
          <span className={'automations-pill' + (value.enabled ? ' blue' : '')}>
            {manual ? 'Manual only' : draft.enabled ? 'On' : 'Off'}
          </span>
          {automation && summary && (
            <>
              {test}
              <RunNow automation={automation} disabled={dirty} onRun={onRun} />
            </>
          )}
        </>,
      )}
      {!automation && page !== 'Drivers' && <Progress step={page} go={go} />}
      <div className="automations-stage" inert={save.busy}>
        {(editing || page === 'Drivers') && <h2>{page}</h2>}
        {summary && (
          <>
            <Summary draft={draft} overview={overview} weekly={weekly} preview={preview} go={go} />
            <RecipientList reading={reading} expanded inspect={setTestCode} />
          </>
        )}
        {page === 'Schedule' && <ScheduleStep {...step} weekly={weekly} />}
        {page === 'Delivery' && <DeliveryStep {...step} overview={overview} reading={reading} />}
        {page === 'Message' && (
          <MessageStep {...step} words={template.words} weekly={weekly} reading={reading} />
        )}
        {page === 'Drivers' && (
          <DriversStep {...step} overview={overview} weekly={weekly} reading={reading} />
        )}
        {review && (
          <ReviewStep
            {...step}
            overview={overview}
            reading={reading}
            go={go}
            inspect={setTestCode}
            test={test}
          />
        )}
      </div>
      <div className="automations-footer">
        {summary && (
          <button className="danger" onClick={() => setDeleting(true)}>
            Delete
          </button>
        )}
        {review && automation ? (
          <button onClick={() => go('Summary')}>Back to setup</button>
        ) : (
          !automation && previous && <button onClick={() => go(previous)}>Previous</button>
        )}
        {review ? (
          <button
            ref={saver}
            className="primary"
            disabled={save.busy || !saveable || !current}
            onClick={async () => {
              if (await save.run()) goOn(onDone);
            }}
          >
            {automation ? 'Save changes' : 'Save automation'}
          </button>
        ) : (
          <button className="primary" onClick={advance}>
            {summary
              ? 'Review'
              : editing || page === 'Drivers'
                ? 'Done'
                : 'Continue to ' + next?.toLowerCase()}
          </button>
        )}
      </div>
      {asking}
      {deleting && automation && (
        <ConfirmDialog
          title={`Delete ${automation.name}?`}
          confirm="Delete"
          tone="danger"
          busy={remove.busy}
          onConfirm={() => void remove.run()}
          onCancel={() => setDeleting(false)}
        >
          It stops sending, and its history goes with it.
        </ConfirmDialog>
      )}
    </div>
  );
}
