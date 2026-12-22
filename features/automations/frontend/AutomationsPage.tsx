import { useEffect, useState, type ReactNode } from 'react';
import { ArrowLeft, Plus } from 'lucide-react';
import type { DspView } from '../../../core/accounts/api/index.js';
import { holdAddress } from '../../../core/shell/frontend/runtime/holds.js';
import { LeaveGuards, leaving, type Guards } from '../../../core/shell/frontend/runtime/leave.js';
import { useHashQuery } from '../../../core/shell/frontend/runtime/navigation.js';
import { can } from '../../../core/shell/frontend/runtime/permissions.js';
import { useAction } from '../../../core/shell/frontend/runtime/useAction.js';
import { DataState, Empty, Header, Tabs } from '../../../core/shell/frontend/ui/index.js';
import { switchAutomation, useAutomations } from '../api/client.js';
import type { Automation } from '../api/index.js';
import { AutomationList } from './AutomationList.js';
import { Editor } from './Editor.js';
import { History } from './History.js';
import { Templates } from './Templates.js';
import { show, showing, type Showing } from './address.js';
import './automations.css';

/** A page's heading under the list: the way back, its name, and what it does. */
function Heading({
  title,
  onBack,
  children,
}: {
  title: string;
  onBack: () => void;
  children?: ReactNode;
}) {
  return (
    <div className="page-heading automations-heading">
      <div className="automations-title">
        <button type="button" className="icon-button" aria-label="Back" onClick={onBack}>
          <ArrowLeft size={18} />
        </button>
        <h1>{title}</h1>
      </div>
      <div className="heading-actions">{children}</div>
    </div>
  );
}

export function AutomationsPage({ view }: { view: DspView }) {
  const [at, setAt] = useHashQuery(showing);
  const { data, current, error, refresh } = useAutomations(at.view === 'edit' ? at.id : undefined);
  // A switch shows where it was last put at once, until that is saved.
  const [switched, setSwitched] = useState<Record<string, { enabled: boolean }>>({});
  const manages = can(view, 'automations.manage');
  const zone = view.dsp.timezone;
  // The editor open is asked before the page shows something else, or the address moves on.
  const [guards] = useState<Guards>(() => new Set());
  useEffect(() => holdAddress((then) => leaving(guards, then)), [guards]);
  // What an editor saved or deleted leaves nothing to ask about, so it moves at once.
  const move = (next: Showing) => {
    show(next);
    setAt(next);
  };
  const ran = (id: string) => {
    refresh();
    move({ view: 'history', id });
  };
  const go = (next: Showing) => leaving(guards, () => move(next));
  const back = () => go({ view: 'list' });
  const toggle = useAction(async (automation: Automation, enabled: boolean) => {
    const put = { enabled };
    setSwitched((before) => ({ ...before, [automation.id]: put }));
    try {
      await switchAutomation(automation.id, enabled);
    } finally {
      setSwitched((now) => {
        const { [automation.id]: last, ...rest } = now;
        return last === put ? rest : now;
      });
    }
  });
  return (
    <LeaveGuards value={guards}>
      <DataState data={data} error={error} retry={refresh}>
        {(overview) => {
          const automations = overview.automations.map((each) => ({
            ...each,
            ...switched[each.id],
          }));
          const template = (id: string) => overview.templates.find((each) => each.id === id);
          if (at.view === 'templates' && manages) {
            return (
              <>
                <Heading title="New automation" onBack={back} />
                <Templates
                  templates={overview.templates}
                  onUse={({ id }) => go({ view: 'new', template: id })}
                />
              </>
            );
          }
          const made = at.view === 'new' && manages ? template(at.template) : undefined;
          if (made) {
            return (
              <Editor
                key={made.id}
                template={made}
                overview={overview}
                heading={(actions) => (
                  <Heading title={made.name} onBack={() => go({ view: 'templates' })}>
                    {actions}
                  </Heading>
                )}
                refreshOverview={refresh}
                onRun={ran}
                onDone={() => move({ view: 'list' })}
              />
            );
          }
          const open =
            at.view === 'edit' || at.view === 'history'
              ? automations.find((each) => each.id === at.id)
              : undefined;
          const from = open && template(open.template);
          if (open && from) {
            const tabs = manages && (
              <div className="automations-tabs">
                <Tabs
                  label={open.name}
                  value={at.view}
                  onChange={(next) => go({ view: next as 'edit' | 'history', id: open.id })}
                  items={[
                    ['edit', 'Setup'],
                    ['history', 'History'],
                  ]}
                />
              </div>
            );
            const edits = at.view === 'edit' && manages;
            // An editor keeps what it opens with, so it opens only on the automation as it is now.
            return edits && current ? (
              <Editor
                key={open.id}
                template={from}
                overview={overview}
                automation={open}
                heading={(actions) => (
                  <>
                    <Heading title={open.name} onBack={back}>
                      {actions}
                    </Heading>
                    {tabs}
                  </>
                )}
                refreshOverview={refresh}
                onRun={ran}
                onDone={() => move({ view: 'list' })}
              />
            ) : (
              <>
                <Heading title={open.name} onBack={back} />
                {tabs}
                {edits ? (
                  <DataState data={undefined} failed={Boolean(error)} retry={refresh}>
                    {() => null}
                  </DataState>
                ) : (
                  <History id={open.id} zone={zone} />
                )}
              </>
            );
          }
          return (
            <>
              <Header title="Automations">
                {manages && (
                  <button
                    type="button"
                    className="primary"
                    onClick={() => go({ view: 'templates' })}
                  >
                    <Plus size={18} />
                    New automation
                  </button>
                )}
              </Header>
              {automations.length === 0 && !manages ? (
                <Empty title="No automations yet" />
              ) : (
                <AutomationList
                  overview={{ ...overview, automations }}
                  zone={zone}
                  manages={manages}
                  onToggle={(automation, enabled) => void toggle.run(automation, enabled)}
                  onOpen={go}
                  onRun={ran}
                />
              )}
            </>
          );
        }}
      </DataState>
    </LeaveGuards>
  );
}
