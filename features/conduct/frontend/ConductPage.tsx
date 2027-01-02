import { useCallback, useEffect, useRef, useState } from 'react';
import { Plus } from 'lucide-react';
import type { DspView } from '../../../core/accounts/api/index.js';
import { DataState, ErrorBox, Header, Tabs } from '../../../core/shell/frontend/ui/index.js';
import type { ConductOverview, ConductSaved, ConductWriteup } from '../api/index.js';
import { useAction } from '../../../core/shell/frontend/runtime/useAction.js';
import { can } from '../../../core/shell/frontend/runtime/permissions.js';
import { LeaveGuards, type Guards } from '../../../core/shell/frontend/runtime/leave.js';
import { HostedTab, usePageTabs } from '../../../core/shell/frontend/runtime/PageTabs.js';
import { unfinishedKey } from '../../../core/shell/frontend/runtime/unfinished.js';
import { usePrintNotice } from './notice/usePrintNotice.js';
import { type HistoryFilters, useWriteup } from '../api/client.js';
import { useConductAddress, type ConductAddress } from './address.js';
import { WriteupForm } from './compose/WriteupForm.js';
import { draftOf, emptyDraft } from './compose/draft.js';
import { DriverView } from './drivers/DriverView.js';
import { DriversTab } from './drivers/DriversTab.js';
import { useConduct } from './useConduct.js';
import { useMarkSigned } from './writeups/useMarkSigned.js';
import { WriteupView } from './writeups/WriteupView.js';
import { WriteupsTab } from './writeups/WriteupsTab.js';

/** Changing a writeup not yet signed: the form, once the writeup is read. */
function EditWriteup({
  id,
  ...form
}: { id: string } & Omit<Parameters<typeof WriteupForm>[0], 'initial' | 'editing' | 'keptAs'>) {
  const read = useWriteup(id);
  return (
    <DataState data={read.data} error={read.error} retry={read.refresh}>
      {(writeup) => <WriteupForm {...form} initial={draftOf(writeup)} editing={writeup} />}
    </DataState>
  );
}

/**
 * The drivers and the writeups, in tabs, with a writeup marked signed from its row, and the
 * tabs other features add to the page after them.
 */
function Lists({
  overview,
  tab,
  open,
  take,
  filters,
  change,
  write,
}: {
  overview: ConductOverview;
  tab: 'drivers' | 'writeups';
  open: (address: ConductAddress, options?: { replace?: boolean }) => void;
  take: () => void;
  filters: HistoryFilters;
  change: (filters: HistoryFilters) => void;
  write: () => void;
}) {
  const { markSigned, dialog } = useMarkSigned(overview, take);
  const tabs = usePageTabs('conduct', [
    ['writeups', 'Writeups'],
    ['drivers', 'Drivers'],
  ]);
  return (
    <>
      <Header title="Conduct">
        <button type="button" className="primary" onClick={write}>
          <Plus size={16} />
          New writeup
        </button>
      </Header>
      <Tabs
        label="Conduct"
        value={tabs.open?.id ?? tab}
        items={tabs.items}
        links={tabs.links}
        onIntent={tabs.warm}
        onChange={(id) =>
          tabs.change(id, (own) =>
            open(
              { view: 'list', tab: own === 'drivers' ? 'drivers' : 'writeups', filters },
              { replace: true },
            ),
          )
        }
      />
      {tabs.open ? (
        <HostedTab tab={tabs.open} />
      ) : tab === 'drivers' ? (
        <DriversTab
          overview={overview}
          filters={filters}
          change={change}
          openDriver={(person) => open({ view: 'driver', person })}
        />
      ) : (
        <WriteupsTab
          overview={overview}
          filters={filters}
          change={change}
          openWriteup={(id) => open({ view: 'writeup', id })}
          markSigned={markSigned}
        />
      )}
      {dialog}
    </>
  );
}

/** Conduct: its drivers and writeups, one driver, one writeup, or one being written. */
export function ConductPage({ view }: { view: DspView }) {
  const { overview, error, refresh, take, reload } = useConduct(view.dsp.timezone);
  const [guards] = useState<Guards>(() => new Set());
  const { address, open, back, filters } = useConductAddress(guards);
  const [toSend, setToSend] = useState<ConductWriteup>();
  const [toPrint, setToPrint] = useState<ConductWriteup>();
  const clearPrint = useCallback(() => setToPrint(undefined), []);
  const navigation = useRef(0);
  useEffect(() => {
    const moved = () => navigation.current++;
    window.addEventListener('hashchange', moved);
    return () => {
      moved();
      window.removeEventListener('hashchange', moved);
    };
  }, []);
  const start = useAction(async (person?: string) => {
    const started = navigation.current;
    const from = window.location.hash;
    await reload();
    if (started === navigation.current && from === window.location.hash)
      open({ view: 'write', person });
  });
  const supervisorName = `${view.acting.firstName} ${view.acting.lastName}`;
  return (
    <LeaveGuards value={guards}>
      <DataState data={overview} error={error} retry={refresh}>
        {(overview) => {
          const opened = (saved: ConductSaved, next: 'save' | 'print' | 'send') => {
            take();
            open({ view: 'writeup', id: saved.writeup.id }, { replace: true, saved: true });
            if (next === 'print') setToPrint(saved.writeup);
            setToSend(next === 'send' ? saved.writeup : undefined);
          };
          switch (address.view) {
            case 'list':
              return (
                <Lists
                  overview={overview}
                  tab={address.tab}
                  filters={filters}
                  change={(filters) => open({ ...address, filters }, { replace: true })}
                  open={open}
                  take={() => take()}
                  write={() => {
                    void start.run();
                  }}
                />
              );
            case 'driver':
              return (
                <DriverView
                  key={address.person}
                  overview={overview}
                  code={address.person}
                  back={back}
                  write={() => {
                    void start.run(address.person);
                  }}
                  openWriteup={(id) => open({ view: 'writeup', id })}
                  take={take}
                />
              );
            case 'writeup':
              return (
                <WriteupView
                  key={address.id}
                  overview={overview}
                  id={address.id}
                  timezone={view.dsp.timezone}
                  sendOnOpen={toSend?.id === address.id ? toSend.revision : undefined}
                  openedSend={() => setToSend(undefined)}
                  manages={can(view, 'conduct.manage')}
                  back={back}
                  edit={() => open({ view: 'write', edit: address.id })}
                  take={take}
                />
              );
            case 'write':
              return address.edit ? (
                <EditWriteup
                  key={address.edit}
                  id={address.edit}
                  overview={overview}
                  supervisorName={supervisorName}
                  cancel={back}
                  saved={opened}
                />
              ) : (
                <WriteupForm
                  key={address.person ?? ''}
                  overview={overview}
                  initial={emptyDraft(overview.today, address.person)}
                  keptAs={unfinishedKey(
                    view.acting.id,
                    view.dsp.id,
                    `conduct.new:${address.person ?? ''}`,
                  )}
                  supervisorName={supervisorName}
                  cancel={back}
                  saved={opened}
                />
              );
          }
        }}
      </DataState>
      {toPrint && address.view === 'writeup' && address.id === toPrint.id && (
        <SavedPrint key={toPrint.id} writeup={toPrint} closed={clearPrint} />
      )}
    </LeaveGuards>
  );
}

function SavedPrint({ writeup, closed }: { writeup: ConductWriteup; closed: () => void }) {
  useEffect(() => () => closed(), [closed]);
  const printing = usePrintNotice();
  const [started, setStarted] = useState(false);
  useEffect(() => {
    if (!started) {
      setStarted(true);
      printing.print(writeup);
    }
  }, [started, printing, writeup]);
  return (
    <>
      <ErrorBox message={printing.error} />
      {printing.sheet}
    </>
  );
}
