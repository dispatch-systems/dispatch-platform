import { useEffect, useRef, useState, type ReactNode, type RefObject } from 'react';
import { ChevronDown, CircleCheck, CircleX, Globe, Plus, RefreshCw } from 'lucide-react';
import type { ScheduledCollection, ScheduleRule } from '../../api/index.js';
import { collectNow, previewRules, saveRules, switchSchedule } from '../../api/client.js';
import { ApiError, errorLabel } from '../../../shell/frontend/runtime/api.js';
import { useFeedback } from '../../../shell/frontend/runtime/feedback.js';
import type { Leave } from '../../../shell/frontend/runtime/leave.js';
import {
  useScheduleEdits,
  useSchedulePreview,
} from '../../../shell/frontend/runtime/useScheduleEdits.js';
import { useTabAsks } from '../../../shell/frontend/runtime/useUnsavedEdits.js';
import { scheduleIssue } from '../../../shell/frontend/runtime/schedule-issues.js';
import { randomId } from '../../../shell/frontend/lib/random-id.js';
import { timezoneName } from '../../../shell/frontend/lib/format.js';
import { Empty, ErrorBox, Popover } from '../../../shell/frontend/ui/index.js';
import { CollectionIcon } from './CollectionIcon.js';
import { RuleEditor } from './RuleEditor.js';
import { WeekPreview, runDay, until } from './WeekPreview.js';
import { finished, newRule, type Draft } from './rules.js';

// One collection's schedule on the Collectors page: when it last ran and runs next, on or off
// and Collect now, and its rules, edited together and saved or discarded together, as they'd
// run this week and next; then the settings that go with it, each section saved on its own.

/** What a change of a collection answered: all of it, or only what the change set. */
export type Answer = Pick<ScheduledCollection, 'collection'> & Partial<ScheduledCollection>;

const draftsOf = (rules: ScheduleRule[]): Draft[] =>
  rules.map(({ nextRun: _next, lastError: _error, ...rule }) => ({ ...rule, key: rule.id! }));

export function CollectionSchedule({
  collection,
  timezone,
  leaveRef,
  saved,
  refresh,
  settings,
}: {
  collection: ScheduledCollection;
  timezone: string;
  /** Where the page asks before it shows another collection. */
  leaveRef: RefObject<Leave | null>;
  /** Shows what a change of the collection answered, the rest of it as it's shown now. */
  saved: (answer: Answer) => void;
  /** Reads the collections again. */
  refresh: () => void;
  /** The settings that go with it, as Settings draws them. */
  settings?: ReactNode;
}) {
  const { notify } = useFeedback();
  // Its saves, the switch's and the rules', go one after another, each from the revision the one
  // before answered with.
  const queue = useRef(Promise.resolve());
  const revision = useRef(collection.revision);
  const edits = useScheduleEdits({
    read: collection,
    draftsOf,
    finished,
    save: async (rules) => {
      const saving = queue.current.then(() =>
        saveRules(collection.collection, rules, revision.current),
      );
      queue.current = saving.then(
        () => undefined,
        () => undefined,
      );
      const answer = await saving;
      revision.current = answer.revision;
      saved(answer);
      return answer;
    },
    refusal: 'schedule_changed',
    refresh,
    sentence: `${collection.label}’s schedule has unsaved changes.`,
  });
  const { drafts, dirty, stale, saving, leave } = edits;
  const { busy, error } = saving;
  revision.current = edits.revision;
  useTabAsks(dirty);
  useEffect(() => {
    leaveRef.current = leave;
  });
  const preview = useSchedulePreview(collection.collection, edits.rules, previewRules);

  // The switch shows as turned at once and saves behind it, nothing else held back; turns made
  // while it saves are sent after it, the last one winning, and it shows the collection's own
  // answer once they are done.
  const [turned, setTurned] = useState<boolean>();
  const wanted = useRef<boolean>(undefined);
  const on = turned ?? collection.enabled;
  function turn(enabled: boolean) {
    setTurned(enabled);
    saving.clear();
    const under = wanted.current !== undefined;
    wanted.current = enabled;
    if (under) return;
    queue.current = queue.current.then(async () => {
      try {
        let sent: boolean | undefined;
        while (wanted.current !== sent) {
          sent = wanted.current!;
          const answer = await switchSchedule(collection.collection, sent, revision.current);
          // The rules are as they were: edits of them carry on from the new revision.
          revision.current = answer.revision;
          edits.carryOn(answer.revision);
          saved(answer);
        }
      } catch (cause) {
        saving.fail(cause);
        if (cause instanceof ApiError && cause.code === 'schedule_changed') refresh();
      } finally {
        wanted.current = undefined;
        setTurned(undefined);
      }
    });
  }
  async function collect(collects: ScheduledCollection['collection']) {
    saving.clear();
    try {
      await collectNow(collection.collection, collects, randomId());
      notify(`${collection.label} collection queued`);
      saved({ collection: collection.collection, running: true });
    } catch (cause) {
      saving.fail(cause);
    }
  }

  const issues = new Map(
    collection.rules.map((rule) => [
      rule.id,
      rule.lastError ? (scheduleIssue(rule.lastError) ?? errorLabel(rule.lastError)) : undefined,
    ]),
  );
  return (
    <section className="collectors-detail" aria-label={collection.label}>
      <header className="collectors-head">
        <div className="collectors-ident">
          <span className="collectors-tile">
            <CollectionIcon feature={collection.feature} size={20} />
          </span>
          <div>
            <h2>{collection.label}</h2>
            <p>{collection.collectorLabel}</p>
          </div>
        </div>
        <LastRun collection={collection} timezone={timezone} />
        <dl className="collectors-stat">
          <dt>Next run</dt>
          <dd>
            {on && collection.nextRun ? (
              <>
                {runDay(collection.nextRun, timezone)}
                <small>{until(collection.nextRun, timezone)}</small>
              </>
            ) : collection.rules.length ? (
              'Off'
            ) : (
              'Not scheduled'
            )}
          </dd>
        </dl>
        <div className="collectors-head-actions">
          {collection.rules.length > 0 && (
            <label className="settings-toggle">
              <input
                type="checkbox"
                role="switch"
                aria-label="On schedule"
                checked={on}
                onChange={(e) => void turn(e.target.checked)}
              />
            </label>
          )}
          {collection.canCollect && (
            <CollectNow collection={collection} disabled={collection.running} collect={collect} />
          )}
        </div>
      </header>
      <div className="collectors-body">
        <div className="collectors-section-head">
          <div>
            <h3>Schedule</h3>
            <span className="collectors-zone">
              <Globe size={13} />
              {timezoneName(timezone)}
            </span>
          </div>
          <button
            type="button"
            className="text-button"
            disabled={busy}
            onClick={() => edits.add(newRule(collection.collection, randomId()))}
          >
            <Plus size={15} />
            Add rule
          </button>
        </div>
        {drafts.length ? (
          drafts.map((rule, place) => (
            <RuleEditor
              key={rule.key}
              rule={rule}
              place={place}
              open={edits.open === rule.key}
              choice={collection.choice}
              issue={collection.enabled ? issues.get(rule.id) : undefined}
              disabled={busy}
              change={edits.change}
              toggle={() => edits.toggle(rule.key)}
              remove={() => edits.remove(rule.key)}
            />
          ))
        ) : (
          <Empty title="Not scheduled" />
        )}
      </div>
      {drafts.length > 0 && (
        <WeekPreview
          rules={edits.rules}
          timezone={timezone}
          runs={preview?.runs}
          off={collection.rules.length > 0 && !on}
        />
      )}
      {(dirty || error) && (
        <footer className="collectors-actions">
          <ErrorBox message={error} />
          {stale && (
            <button
              type="button"
              disabled={busy || collection.revision === edits.revision}
              onClick={edits.discard}
            >
              Reload schedule
            </button>
          )}
          {dirty && (
            <>
              <button type="button" disabled={busy} onClick={edits.discard}>
                Cancel
              </button>
              <button
                type="button"
                className="primary"
                disabled={busy || !edits.whole || stale}
                onClick={() => void saving.run()}
              >
                {busy ? 'Saving…' : 'Save'}
              </button>
            </>
          )}
        </footer>
      )}
      {settings && <div className="collectors-settings">{settings}</div>}
      {edits.asking}
    </section>
  );
}

/** How the collection's latest run ended, or that one is under way. */
function LastRun({ collection, timezone }: { collection: ScheduledCollection; timezone: string }) {
  const last = collection.lastRun;
  return (
    <dl className="collectors-stat">
      <dt>Last run</dt>
      <dd>
        {collection.running ? (
          collection.message || 'Collecting'
        ) : last ? (
          <>
            {last.status === 'succeeded' ? (
              <CircleCheck size={15} className="run-ok" aria-label="Succeeded" />
            ) : (
              <CircleX size={15} className="run-failed" aria-label="Failed" />
            )}
            {runDay(last.at, timezone)}
            {last.status !== 'succeeded' && last.error && (
              <small>{errorLabel(last.error) ?? 'Failed'}</small>
            )}
          </>
        ) : (
          'Never'
        )}
      </dd>
    </dl>
  );
}

/** Collect now: what one scheduled run collects, or for a collection whose rules choose what they read, each choice. */
function CollectNow({
  collection,
  disabled,
  collect,
}: {
  collection: ScheduledCollection;
  disabled: boolean;
  collect: (collects: ScheduledCollection['collection']) => Promise<void>;
}) {
  const [busy, setBusy] = useState(false);
  const run = async (collects: ScheduledCollection['collection']) => {
    setBusy(true);
    await collect(collects).finally(() => setBusy(false));
  };
  if (!collection.choice)
    return (
      <button
        type="button"
        disabled={disabled || busy}
        onClick={() => void run(collection.collection)}
      >
        <RefreshCw size={15} />
        Collect now
      </button>
    );
  return (
    <Popover
      className="collectors-collect"
      label="Collect now"
      triggerClassName={disabled || busy ? 'is-disabled' : undefined}
      trigger={
        <>
          <RefreshCw size={15} />
          Collect now
          <ChevronDown size={14} />
        </>
      }
      anchored
    >
      {collection.choice.options.map((option) => (
        <button
          type="button"
          key={option.collection}
          disabled={disabled || busy}
          onClick={() => void run(option.collection)}
        >
          {option.label}
        </button>
      ))}
    </Popover>
  );
}
