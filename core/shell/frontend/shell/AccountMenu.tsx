import { Fragment, Suspense } from 'react';
import { ChevronDown, LogOut, ArrowDownUp, ArrowUpRight } from 'lucide-react';
import type { DspView, SessionView } from '../../../accounts/api/index.js';
import { Popover } from '../ui/Popover.js';
import { initials, personTone } from '../lib/avatar.js';
import { sourceLink } from '../lib/source.js';
import type { accountActions } from '../runtime/slots.js';

/** The person signed in, at the foot of the sidebar, and the menu of their account. */
export function AccountMenu({
  session,
  view,
  actions,
  openAction,
  loadEdit,
  editSidebar,
  logout,
}: {
  session: SessionView;
  view?: DspView;
  actions: ReturnType<typeof accountActions>;
  openAction: (id: string) => void;
  /** Warms what arranging the sidebar needs, as its item is pointed at. */
  loadEdit: () => Promise<unknown>;
  /** Begins arranging the app's sidebar, for a member who may. */
  editSidebar?: () => void;
  logout: () => void;
}) {
  // Who the person is here: in the DSP a platform owner's account is linked to, its person.
  const user = view && !view.acting.platformOwner ? view.acting : session.user;
  const name = `${user.firstName} ${user.lastName}`;
  const source = sourceLink(session.source);
  return (
    <div className="sidebar-account">
      <Popover
        className="account-menu"
        triggerClassName="account-button"
        label="Account menu"
        trigger={
          <>
            <span className={`person-avatar avatar ${personTone(name)}`}>{initials(name)}</span>
            <span className="account-copy">
              <strong>{name}</strong>
              <span>
                {user.platformOwner
                  ? `Platform owner${view ? ' · Viewing DSP' : ''}`
                  : view
                    ? (view.actingRole ?? view.role.name)
                    : 'Team member'}
              </span>
            </span>
            <Suspense fallback={null}>
              {actions.map((action) =>
                action.indicator ? (
                  <Fragment key={action.id}>{action.indicator({ session, view })}</Fragment>
                ) : null,
              )}
            </Suspense>
            <ChevronDown aria-hidden="true" />
          </>
        }
      >
        <a href={source.href} target="_blank" rel="noreferrer">
          Source code
          <span className="source-version">
            {source.label}
            <ArrowUpRight aria-hidden="true" />
          </span>
        </a>
        {actions.map(({ id, label: actionLabel, icon: Icon, preload }) => (
          <button
            key={id}
            onPointerEnter={() => void preload().catch(() => undefined)}
            onFocus={() => void preload().catch(() => undefined)}
            onClick={() => openAction(id)}
          >
            {Icon && <Icon size={16} />}
            {actionLabel}
          </button>
        ))}
        {editSidebar && (
          <button
            onPointerEnter={() => void loadEdit().catch(() => undefined)}
            onFocus={() => void loadEdit().catch(() => undefined)}
            onClick={editSidebar}
          >
            <ArrowDownUp size={16} />
            Edit sidebar
          </button>
        )}
        {!session.readOnly && (
          <button className="danger" onClick={logout}>
            <LogOut size={16} />
            Sign out
          </button>
        )}
      </Popover>
    </div>
  );
}
