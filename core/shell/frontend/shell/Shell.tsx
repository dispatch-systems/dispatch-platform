import { lazy, Suspense, useCallback, useEffect, useMemo, useState, type ReactNode } from 'react';
import { X } from 'lucide-react';
import type { DspView, SessionView, SidebarArrangement } from '../../../accounts/api/index.js';
import { Brand } from '../runtime/Brand.js';
import { AppMenu, MenuButton } from '../ui/MenuButton.js';
import { SidebarHead } from '../ui/SidebarHead.js';
import { usePreference } from '../runtime/preferences.js';
import { keepToEnd, useBarCovered, useFillRequested } from '../runtime/fills.js';
import {
  accountActions,
  arranged,
  keptItems,
  moved,
  hiding,
  type Sidebar,
} from '../runtime/slots.js';
import { AccountMenu } from './AccountMenu.js';
import { DrawnSidebar, NavList, type NavItem } from './NavList.js';
import { SidebarPanels } from './SidebarPanels.js';
import { useDrawer } from './useDrawer.js';
import { useSidebarList } from './useSidebarList.js';
import { Watchers } from './Watchers.js';
/** The sidebar of a member who never arranged it: the app's own. */
const unarranged: SidebarArrangement = { order: [], hidden: [] };
// Loaded as the member asks to arrange the sidebar, with what dragging needs.
const loadEdit = () => import('./SidebarEdit.js');
const SidebarEdit = lazy(() => loadEdit().then((module) => ({ default: module.SidebarEdit })));
// Only a platform owner viewing a DSP sees them, so they load then.
const DspViewBanner = lazy(() =>
  import('./DspViewBanner.js').then((module) => ({ default: module.DspViewBanner })),
);
const DspViewPanel = lazy(() =>
  import('./DspViewBanner.js').then((module) => ({ default: module.DspViewPanel })),
);

export function Shell({
  session,
  view,
  dspId,
  page,
  current,
  label,
  pending = false,
  fills = false,
  navigation,
  logout,
  exitView,
  viewAs,
  sidebar,
  children,
}: {
  session: SessionView;
  view?: DspView;
  dspId?: string;
  page: string;
  /** The item of the app's sidebar the open page belongs to. */
  current: string;
  label: string;
  pending?: boolean;
  /**
   * Whether the open page fills the window, its parts scrolling within it. A part of it may ask
   * for that too, with `useFillsWindow`.
   */
  fills?: boolean;
  /** The app's sidebar: its pages, and its sidebars of pages with theirs. */
  navigation: readonly NavItem[];
  logout: () => void;
  exitView: () => void;
  viewAs: (roleId?: string) => void;
  /** The sidebar of pages the open page is under, which the sidebar shows as the page opens. */
  sidebar?: Sidebar;
  children: ReactNode;
}) {
  const [accountAction, setAccountAction] = useState<string>();
  const actions = session.readOnly ? [] : accountActions({ session, view });
  const openedAction = actions.find((action) => action.id === accountAction);
  const filled = useFillRequested() || fills;
  const covered = useBarCovered();
  // The DSP a platform owner is viewing, with the banner over it and its controls in the drawer.
  const viewing = session.user.platformOwner ? view : undefined;
  useEffect(() => {
    document.title = `${label} · Dispatch`;
  }, [label]);
  useEffect(() => (filled ? keepToEnd() : undefined), [filled]);
  const { drawer, mobile, setMobile, close } = useDrawer(page, dspId);
  // The button that opens the drawer: in the bar, or in the heading of a page that takes the
  // bar's place, which holds it while it's drawn.
  const [holders, setHolders] = useState<ReadonlySet<object>>(() => new Set());
  const headed = holders.size > 0;
  const held = useCallback((part: object, holds: boolean) => {
    setHolders((now) => {
      const next = new Set(now);
      if (holds) next.add(part);
      else next.delete(part);
      return next;
    });
  }, []);
  const menu = useMemo(
    () => ({ open: () => setMobile(true), viewing: Boolean(viewing), held }),
    [viewing, held, setMobile],
  );
  const opened = `${dspId ?? ''}/${page}`;
  const { shown, open, back, showApp } = useSidebarList({ opened, sidebar, pending, drawer });
  // The app's sidebar, a DSP's as its member arranged it, between the page it opens on and
  // Settings; any other as the app lists it, its last item set apart.
  const saved = usePreference(view, 'shell.sidebar');
  const arrangement = saved.value ?? unarranged;
  const { first, movable, last } = useMemo(
    () => arranged(navigation, view ? keptItems() : {}, arrangement),
    [navigation, view, arrangement],
  );
  const listed = view
    ? [first, ...movable.filter((item) => !arrangement.hidden.includes(item.id)), last].filter(
        (item) => item !== undefined,
      )
    : navigation;
  // The page the member began arranging it on: opening another ends it.
  const [arranging, setArranging] = useState<string>();
  const edits = Boolean(view) && !session.readOnly;
  const pages = (
    <NavList
      label="Primary navigation"
      items={listed}
      current={sidebar?.id ?? current}
      apart={view ? last?.id : navigation.at(-1)?.id}
      dspId={dspId}
      open={open}
      close={close}
    />
  );
  return (
    <div className="application">
      <a
        href="#main-content"
        className="skip-link"
        onClick={(event) => {
          event.preventDefault();
          document.getElementById('main-content')?.focus();
        }}
      >
        Skip to content
      </a>
      {mobile && (
        <button className="navigation-backdrop" aria-label="Close navigation" onClick={close} />
      )}
      <aside
        ref={drawer}
        className={`desktop-sidebar ${mobile ? 'navigation-open' : ''}`}
        role={mobile ? 'dialog' : undefined}
        aria-modal={mobile || undefined}
        aria-label={mobile ? 'Navigation' : undefined}
      >
        <button
          className="mobile-navigation-close icon-button"
          aria-label="Close navigation"
          onClick={close}
        >
          <X size={18} />
        </button>
        <div className="sidebar-brand">
          <Brand />
        </div>
        {viewing && (
          <Suspense fallback={null}>
            {/* The drawer closes first, so a page asking about unsaved changes can be answered. */}
            <DspViewPanel
              view={viewing}
              viewAs={(roleId) => {
                close();
                viewAs(roleId);
              }}
              exitView={() => {
                close();
                exitView();
              }}
            />
          </Suspense>
        )}
        <SidebarPanels
          shown={shown}
          draw={(panel) => {
            if (!panel)
              return edits && arranging === opened ? (
                <Suspense fallback={pages}>
                  <SidebarEdit
                    items={movable}
                    arrangement={arrangement}
                    first={first}
                    last={last}
                    move={(id, after) =>
                      saved.change((now = unarranged) =>
                        moved(
                          now,
                          arranged(navigation, keptItems(), now).movable.map((item) => item.id),
                          id,
                          after,
                        ),
                      )
                    }
                    hide={(id, hidden) =>
                      saved.change((now = unarranged) => hiding(now, id, hidden))
                    }
                    reset={() => saved.change(() => undefined)}
                    done={() => {
                      setArranging(undefined);
                      drawer.current
                        ?.querySelector<HTMLElement>('.account-button')
                        ?.focus({ preventScroll: true });
                    }}
                  />
                </Suspense>
              ) : (
                pages
              );
            const head = <SidebarHead title={panel.label} back={back} />;
            // The shell's list of its pages, under its way back and its name: the page open
            // highlighted, or the one it is under, as a page of detail is.
            const items = navigation.find((item) => item.sidebar === panel)?.pages ?? [];
            const plainList = (
              <>
                {head}
                <NavList
                  label={panel.label}
                  items={items}
                  current={items.some((item) => item.id === page) ? page : current}
                  dspId={dspId}
                  close={close}
                />
              </>
            );
            return panel.draw ? (
              <DrawnSidebar
                drawing={panel.draw}
                loading={head}
                fallback={plainList}
                session={session}
                view={view}
                dspId={dspId}
                page={page}
                back={back}
                close={close}
              />
            ) : (
              plainList
            );
          }}
        />
        <AccountMenu
          session={session}
          view={view}
          actions={actions}
          openAction={(id) => {
            close();
            setAccountAction(id);
          }}
          loadEdit={loadEdit}
          editSidebar={
            edits
              ? () => {
                  // The app's own list is the one arranged, whichever the sidebar shows.
                  showApp();
                  setArranging(opened);
                }
              : undefined
          }
          logout={logout}
        />
      </aside>
      <AppMenu.Provider value={menu}>
        <div
          className={['main-area', filled && 'fills', covered && 'covered', headed && 'headed']
            .filter(Boolean)
            .join(' ')}
          inert={mobile}
        >
          {viewing && (
            <Suspense fallback={null}>
              <DspViewBanner
                view={viewing}
                viewAs={viewAs}
                exitView={exitView}
                readOnly={session.readOnly}
              />
            </Suspense>
          )}
          {/* What runs on every page of the DSP open, anew for another, a banner atop the page. */}
          {view && <Watchers key={view.dsp.id} session={session} view={view} />}
          <header className="topbar">
            {!headed && <MenuButton />}
            {pending && (
              <span className="navigation-progress" role="status">
                Opening page…
              </span>
            )}
          </header>
          <main
            id="main-content"
            className="page-container"
            tabIndex={-1}
            aria-busy={pending || undefined}
            inert={pending}
          >
            {session.readOnly && (
              <p className="observation-notice" role="status">
                Read-only access · Changes are disabled
              </p>
            )}
            {children}
          </main>
        </div>
      </AppMenu.Provider>
      {openedAction && (
        <Suspense fallback={null}>
          {openedAction.render({ session, view, onClose: () => setAccountAction(undefined) })}
        </Suspense>
      )}
    </div>
  );
}
