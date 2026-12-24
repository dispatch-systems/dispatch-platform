import { useEffect, useRef, useState, type ReactNode } from 'react';
import { RunNow } from './RunNow.js';
import { EmployeeTest, SendTest } from './SendTest.js';
import { Progress, Schedule, Summary, steps, type Page } from './Setup.js';
import { Drivers, RecipientList, Review, ScheduleState } from './Review.js';
import { Delivery } from './Delivery.js';
import { changed, inputOf, missing, openDraft, type Change } from './draft.js';
import { recipients } from './recipients.js';

import { useAction } from '../../../core/shell/frontend/runtime/useAction.js';
import { useLeaveGuard, type Leave } from '../../../core/shell/frontend/runtime/leave.js';
import { useSettled } from '../../../core/shell/frontend/runtime/useSettled.js';
import { ConfirmDialog, SaveChangesDialog } from '../../../core/shell/frontend/ui/index.js';
import { addAutomation, deleteAutomation, saveAutomation, usePreview } from '../api/client.js';
import type { Automation, AutomationsOverview, Options, Template } from '../api/index.js';
import { MessageBox } from './MessageBox.js';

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
  const { manual, options } = draft;
  const setOptions = (patch: Partial<Options>) => change({ options: { ...options, ...patch } });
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
  const { sender } = needs;
  const saveable = !needs.message && !sender;
  // Once saved or discarded, nothing is left to ask about, however the page then moves.
  const released = useRef(false);
  // A move asked for while a save is on its way waits for it, and goes on in place of the list.
  const held = useRef<(() => void) | null>(null);
  const save = useAction(async (then: () => void = onDone) => {
    try {
      await (automation ? saveAutomation(automation.id, value) : addAutomation(template.id, value));
    } catch (failure) {
      held.current = null;
      throw failure;
    }
    released.current = true;
    refreshOverview();
    (held.current ?? then)();
  });
  // Changes leave only through Save or Discard; closing the tab drops them silently.
  const dirty = changed(draft, opened);
  const [leaving, setLeaving] = useState<(() => void) | null>(null);
  const guard = useRef<Leave | null>(null);
  useEffect(() => {
    guard.current = (then) => {
      if (released.current) then();
      else if (save.busy) held.current = then;
      else if (dirty) setLeaving(() => then);
      else then();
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
  const root = useRef<HTMLDivElement>(null);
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
  const rows = recipients(preview?.people ?? [], options, overview);
  const drivers = () => go('Drivers');
  const loaded = <ScheduleState preview={preview} error={error} retry={refresh} />;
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
      <div className="automations-stage">
        {(editing || page === 'Drivers') && <h2>{page}</h2>}
        {summary && (
          <Summary value={value} overview={overview} weekly={weekly} preview={preview} go={go} />
        )}
        {page === 'Schedule' && (
          <Schedule
            value={value}
            weekly={weekly}
            initial={draft.time}
            setTime={(time) => change(time ? { manual: false, time } : { manual: true })}
            setBackups={(backups) => change({ backups })}
            setDay={(weekday) => setOptions({ weekday })}
          />
        )}
        {page === 'Delivery' && (
          <Delivery
            overview={overview}
            value={options.delivery}
            onChange={(delivery) => setOptions({ delivery })}
          />
        )}
        {page === 'Message' && (
          <>
            <MessageBox
              value={draft.message}
              words={template.words}
              disabled={false}
              onChange={(message) => change({ message })}
            />
            {weekly && (
              <div className="automations-format">
                <label className="automations-check">
                  <input
                    type="checkbox"
                    checked={options.names}
                    onChange={(e) => setOptions({ names: e.target.checked })}
                  />
                  Shift names
                </label>
                <label className="automations-check">
                  <input
                    type="checkbox"
                    checked={options.daysOff}
                    onChange={(e) => setOptions({ daysOff: e.target.checked })}
                  />
                  Days off
                </label>
              </div>
            )}
          </>
        )}
        {page === 'Drivers' && (
          <>
            {loaded}
            {preview && (
              <Drivers
                rows={rows}
                overview={overview}
                options={options}
                update={(options) => change({ options })}
                weekly={weekly}
              />
            )}
          </>
        )}
        {page !== 'Drivers' && page !== 'Schedule' && (
          <>
            {loaded}
            {preview?.read && !preview.incomplete && rows.length > 0 && (
              <RecipientList
                key={page}
                rows={rows}
                preview={preview}
                expanded={review || summary}
                show={review ? drivers : undefined}
                inspect={preview.canTest && (review || summary) ? setTestCode : undefined}
              />
            )}
            {(review || page === 'Message') && preview && (preview.incomplete || !rows.length) && (
              <Review options={options} text={preview.example} />
            )}
          </>
        )}
        {review && (
          <>
            {needs.message && (
              <button className="text-button" onClick={() => go('Message')}>
                Write a message
              </button>
            )}
            {sender && (
              <button className="text-button" onClick={() => go(sender)}>
                Choose a sender
              </button>
            )}
            <div className="automations-between">
              {!manual && (
                <label className="automations-on">
                  <input
                    type="checkbox"
                    role="switch"
                    checked={draft.enabled}
                    onChange={(event) => change({ enabled: event.target.checked })}
                  />
                  Enable automation
                </label>
              )}
              {test}
            </div>
          </>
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
            className="primary"
            disabled={save.busy || !saveable || !current}
            onClick={() => void save.run()}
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
      {leaving && (
        <SaveChangesDialog
          saveable={saveable && !save.busy}
          discard={() => {
            released.current = true;
            setLeaving(null);
            leaving();
          }}
          save={() => save.run(leaving)}
          stay={() => setLeaving(null)}
        >
          This automation has unsaved changes.
        </SaveChangesDialog>
      )}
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
