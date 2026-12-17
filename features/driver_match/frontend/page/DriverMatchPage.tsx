import { useCallback, useMemo, useState } from 'react';
import { useCollectionUpdates } from '../../../../core/collection/frontend/live-collection.js';
import { hashQuery } from '../../../../core/shell/frontend/runtime/navigation.js';
import { localDate } from '../../../../core/shell/frontend/lib/day.js';
import { DataState, Header, ViewSwitch } from '../../../../core/shell/frontend/ui/index.js';
import type { DriverMatch } from '../../api/index.js';
import { useDriverMatch } from '../../api/client.js';
import { PersonSheet } from '../person/PersonSheet.js';
import { CheckBanner } from './CheckBanner.js';
import { CheckDialog } from './CheckDialog.js';
import { checkList } from './checks.js';
import { Everyone } from './Everyone.js';
import { useView, VIEWS, type View } from './view.js';

/** Driver Match's page: who to check, then everyone, as a list or by face. */
export function DriverMatchPage({ timezone }: { timezone: string }) {
  // A finished collection can bring new people in.
  useCollectionUpdates();
  const request = useDriverMatch();
  const [view, setView] = useView();
  return (
    <div className="driver-match">
      <Header title="Driver Match">
        <ViewSwitch value={view} options={VIEWS} onChange={setView} />
      </Header>
      <DataState data={request.data} error={request.error}>
        {(data) => <People data={data} timezone={timezone} view={view} />}
      </DataState>
    </div>
  );
}

function People({ data, timezone, view }: { data: DriverMatch; timezone: string; view: View }) {
  const checks = useMemo(() => checkList(data.questions, data.people), [data]);
  const queued = useMemo(() => new Set(checks.flatMap((check) => check.codes)), [checks]);
  // A phone conflict opens just this employee's comparison, never another pending question.
  const [focus, setFocus] = useState(() => {
    const code = hashQuery().get('phone');
    return code && data.people.some((person) => person.code === code) ? code : null;
  });
  const phoneChecks = useMemo(
    () =>
      focus
        ? checkList(
            data.questions.filter(
              (q) =>
                q.kind === 'pair' &&
                (q.person === focus || q.candidate === focus) &&
                q.evidence.some((e) => e.kind === 'same_phone'),
            ),
            data.people,
          )
        : [],
    [data, focus],
  );
  const [open, setOpen] = useState<string | null>(() => (phoneChecks.length ? null : focus));
  const closePhone = useCallback(() => setFocus(null), []);
  // The question the dialog opens on, by its place; none while it is closed.
  const [checking, setChecking] = useState<number | null>(null);
  // Only a person a question waits on has a card that opens one.
  const onCheck = useCallback(
    (code: string) => setChecking(checks.findIndex((check) => check.codes.includes(code))),
    [checks],
  );
  const onClose = useCallback(() => setChecking(null), []);
  const today = localDate(timezone);
  return (
    <>
      <CheckBanner checks={checks} onStart={() => setChecking(0)} />
      <Everyone
        people={data.people}
        sources={data.sources}
        queued={queued}
        view={view}
        today={today}
        onOpen={setOpen}
        onCheck={onCheck}
      />
      {focus && !open && <CheckDialog checks={phoneChecks} start={0} onClose={closePhone} />}
      {checking !== null && <CheckDialog checks={checks} start={checking} onClose={onClose} />}
      {open && (
        <PersonSheet
          code={open}
          people={data.people}
          timezone={timezone}
          today={today}
          onClose={() => {
            setOpen(null);
            closePhone();
          }}
        />
      )}
    </>
  );
}
