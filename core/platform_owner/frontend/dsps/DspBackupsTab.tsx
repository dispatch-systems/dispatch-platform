import { useEffect, useRef, useState } from 'react';
import { CircleCheck, CircleX, Download, Globe, LoaderCircle, Plus } from 'lucide-react';
import type { DspSummary } from '../../../accounts/api/index.js';
import type { Backup, BackupRule, DspBackups } from '../../../backups/api/index.js';
import {
  backUpNow,
  downloadBackup,
  previewBackups,
  saveBackupRules,
  switchBackups,
  useDspBackups,
} from '../../../backups/api/client.js';
import { BackupCalendar } from './BackupCalendar.js';
import { BackupRuleEditor } from './BackupRuleEditor.js';
import { finished, newRule, ruleText, until, when, type Draft } from './backupRules.js';
import { errorLabel } from '../../../shell/frontend/runtime/api.js';
import { useAction } from '../../../shell/frontend/runtime/useAction.js';
import {
  useScheduleEdits,
  useSchedulePreview,
} from '../../../shell/frontend/runtime/useScheduleEdits.js';
import { randomId } from '../../../shell/frontend/lib/random-id.js';
import { timezoneName } from '../../../shell/frontend/lib/format.js';
import { Empty, ErrorBox } from '../../../shell/frontend/ui/index.js';
import './backups.css';

// A DSP's Backups tab: when it was last backed up and is next, on or off and Back up now; its
// rules, each on days of the week or dates of the month, how long what it takes is kept and what
// it holds, edited together and saved or discarded together, as they'd run the coming weeks;
// then its backups, newest first, each saved as a zip.

const draftsOf = (rules: BackupRule[]): Draft[] =>
  rules.map(({ nextRun: _next, ...rule }) => ({ ...rule, key: rule.id ?? randomId() }));
const taking = (backup: Backup) => backup.status === 'queued' || backup.status === 'running';

/** "61 MB", "940 KB". */
function size(bytes: number) {
  const units = ['bytes', 'KB', 'MB', 'GB', 'TB'];
  let value = bytes;
  let unit = 0;
  while (value >= 1000 && unit < units.length - 1) {
    value /= 1000;
    unit += 1;
  }
  return `${unit ? value.toFixed(value < 10 ? 1 : 0) : value} ${units[unit]}`;
}

export function DspBackupsTab({ dsp }: { dsp: DspSummary }) {
  const [poll, setPoll] = useState(0);
  const { data, error, refresh } = useDspBackups(dsp.id, poll);
  const busy = !!data?.backups.some(taking);
  // Read again often while one is being taken, and every minute besides, so one the schedule
  // takes shows without a reload.
  useEffect(() => setPoll(busy ? 3000 : 60_000), [busy]);
  if (!data) return <ErrorBox message={error} />;
  return <Backups key={dsp.id} dsp={dsp} read={data} refresh={refresh} error={error} />;
}

function Backups({
  dsp,
  read,
  refresh,
  error: readError,
}: {
  dsp: DspSummary;
  read: DspBackups;
  refresh: () => void;
  error: string;
}) {
  // What the last save answered, shown while what was read is from before it: each save counts
  // the revision up.
  const [saved, setSaved] = useState<DspBackups>();
  const backups = saved && saved.revision > read.revision ? saved : read;
  const zone = backups.timezone;
  const edits = useScheduleEdits({
    read: backups,
    draftsOf,
    finished,
    save: async (rules, revision) => {
      const answer = await saveBackupRules(dsp.id, rules, revision);
      setSaved(answer);
      refresh();
      return answer;
    },
    refusal: 'backup_schedule_changed',
    refresh,
    sentence: `${dsp.name}’s schedule has unsaved changes.`,
  });
  const { drafts, dirty, stale, saving } = edits;
  // Neither changes the rules: edits carry on against the schedule they were read from. The
  // switch shows as turned at once and saves behind it, nothing else held back; turns made while
  // it saves are sent after it, the last one winning, and it shows as turned until the schedule
  // is read again once they are done.
  const [turned, setTurned] = useState<{ on: boolean; read?: DspBackups }>();
  const wanted = useRef<boolean>(undefined);
  const current = useRef(read);
  current.current = read;
  const on = turned && (!turned.read || turned.read === read) ? turned.on : backups.enabled;
  function turn(enabled: boolean) {
    setTurned({ on: enabled });
    const under = wanted.current !== undefined;
    wanted.current = enabled;
    if (under) return;
    void switching.run().then((done) => {
      wanted.current = undefined;
      if (!done) setTurned(undefined);
      refresh();
    });
  }
  const switching = useAction(
    async () => {
      let sent: boolean | undefined;
      while (wanted.current !== sent) {
        sent = wanted.current!;
        await switchBackups(dsp.id, sent);
      }
      setTurned({ on: sent!, read: current.current });
    },
    { inline: true },
  );
  const backingUp = useAction(
    async () => {
      await backUpNow(dsp.id);
      refresh();
    },
    { inline: true },
  );
  // A download asks the owner to confirm it's them first, as it holds the DSP's saved logins.
  const downloading = useAction((id: string) => downloadBackup(dsp.id, id), { inline: true });
  const working = saving.busy;
  const error = saving.error || switching.error || backingUp.error || downloading.error;
  const previewed = useSchedulePreview(dsp.id, dirty ? edits.rules : [], previewBackups);
  const runs = dirty ? previewed : backups;

  const last = backups.backups.find((backup) => !taking(backup));
  const next = backups.upcoming[0];
  const placeOf = (id: string | null) => drafts.findIndex((rule) => rule.id === id);

  return (
    <section className="dsp-backups" aria-label="Backups">
      <header className="backups-head">
        <dl className="backups-stat">
          <dt>Last backup</dt>
          <dd>
            {backups.backups.some(taking) ? (
              <>
                <LoaderCircle size={15} className="backups-spin" aria-hidden="true" />
                Backing up
              </>
            ) : last ? (
              <>
                {last.status === 'succeeded' ? (
                  <CircleCheck size={15} className="run-ok" aria-label="Succeeded" />
                ) : (
                  <CircleX size={15} className="run-failed" aria-label="Failed" />
                )}
                {when(last.finishedAt ?? last.createdAt, zone)}
                {last.size !== null && <small>{size(last.size)}</small>}
              </>
            ) : (
              'None yet'
            )}
          </dd>
        </dl>
        <dl className="backups-stat">
          <dt>Next backup</dt>
          <dd>
            {!backups.configured ? (
              'Not set up'
            ) : next ? (
              <>
                {when(next, zone)}
                <small>{until(next, zone)}</small>
              </>
            ) : backups.rules.length ? (
              'Off'
            ) : (
              'Not scheduled'
            )}
          </dd>
        </dl>
        <div className="backups-head-actions">
          <input
            type="checkbox"
            role="switch"
            aria-label="On schedule"
            checked={on}
            onChange={(e) => turn(e.target.checked)}
          />
          <button
            type="button"
            disabled={backingUp.busy || !backups.configured || backups.backups.some(taking)}
            onClick={() => void backingUp.run()}
          >
            Back up now
          </button>
        </div>
      </header>
      <div className="backups-body">
        <div className="backups-section-head">
          <div>
            <h3>Schedule</h3>
            <span className="backups-zone">
              <Globe size={13} />
              {timezoneName(zone)}
            </span>
          </div>
          <button
            type="button"
            className="text-button"
            disabled={working}
            onClick={() => edits.add(newRule(randomId()))}
          >
            <Plus size={15} />
            Add rule
          </button>
        </div>
        {drafts.length ? (
          drafts.map((rule, place) => (
            <BackupRuleEditor
              key={rule.key}
              rule={rule}
              place={place}
              open={edits.open === rule.key}
              items={backups.items}
              disabled={working}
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
        <BackupCalendar days={runs?.calendar} upcoming={runs?.upcoming} timezone={zone} off={!on} />
      )}
      {(dirty || error || readError) && (
        <footer className="backups-actions">
          <ErrorBox message={error || readError} />
          {stale && (
            <button type="button" disabled={working} onClick={edits.discard}>
              Reload schedule
            </button>
          )}
          {dirty && (
            <>
              <button type="button" disabled={working} onClick={edits.discard}>
                Cancel
              </button>
              <button
                type="button"
                className="primary"
                disabled={working || !edits.whole || stale}
                onClick={() => void saving.run()}
              >
                {working ? 'Saving…' : 'Save'}
              </button>
            </>
          )}
        </footer>
      )}
      <div className="backups-history">
        <div className="backups-section-head">
          <div>
            <h3>Backups</h3>
          </div>
        </div>
        {backups.backups.length ? (
          <ul>
            {backups.backups.map((backup) => {
              const place = placeOf(backup.ruleId);
              const rule = drafts[place];
              return (
                <li key={backup.id}>
                  {taking(backup) ? (
                    <LoaderCircle size={15} className="backups-spin" aria-label="Backing up" />
                  ) : backup.status === 'succeeded' ? (
                    <CircleCheck size={15} className="run-ok" aria-label="Succeeded" />
                  ) : (
                    <CircleX size={15} className="run-failed" aria-label="Failed" />
                  )}
                  <span className="backups-when">{when(backup.createdAt, zone)}</span>
                  <span className="backups-size">
                    {backup.size !== null ? size(backup.size) : ''}
                  </span>
                  <span className="backups-by">
                    {backup.status === 'failed' ? (
                      <span className="backups-error">
                        {errorLabel(backup.error ?? '') ?? 'Failed'}
                      </span>
                    ) : rule ? (
                      <span className="backups-tag backups-rule-tag" data-rule={place % 5}>
                        {ruleText(rule)}
                      </span>
                    ) : (
                      <span className="backups-tag">
                        {backup.ruleId ? 'Removed rule' : 'Manual'}
                      </span>
                    )}
                  </span>
                  {backup.status === 'succeeded' && (
                    <button
                      type="button"
                      className="backups-download"
                      disabled={downloading.busy}
                      onClick={() => void downloading.run(backup.id)}
                    >
                      <Download size={14} aria-hidden="true" />
                      Download
                    </button>
                  )}
                </li>
              );
            })}
          </ul>
        ) : (
          <Empty title="No backups yet" />
        )}
      </div>
      {edits.asking}
    </section>
  );
}
