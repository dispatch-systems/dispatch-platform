import { useLayoutEffect, useRef, useState, type RefObject } from 'react';
import { loadedSidebar, loadSidebar, type Sidebar } from '../runtime/slots.js';

/**
 * Which list the sidebar shows (`shown`): a sidebar of pages, or the app's. `open` shows a
 * sidebar of pages and `back` the app's, each moving the focus with it; `showApp` shows the
 * app's and leaves the focus.
 */
export function useSidebarList({
  opened,
  sidebar,
  pending,
  drawer,
}: {
  /** The page open, in its DSP. */
  opened: string;
  /** The sidebar of pages the open page is under. */
  sidebar?: Sidebar;
  /** Whether a page is opening. */
  pending: boolean;
  drawer: RefObject<HTMLElement | null>;
}) {
  // The list the sidebar shows: as a page opens, the sidebar of pages it is under, or else the
  // app's; then whichever the person opens, or goes back to, the page staying open.
  const [list, setList] = useState({ opened, under: sidebar, shown: sidebar });
  if (list.opened !== opened || list.under !== sidebar)
    setList({ opened, under: sidebar, shown: sidebar });
  // The latest the person asked to open, which one opened before it may no longer show, nor one
  // asked for on a page another has opened in place of since, nor the one shown already.
  const opening = useRef(0);
  const drawn = useRef({ opened, shown: list.shown });
  useLayoutEffect(() => {
    drawn.current = { opened, shown: list.shown };
  });
  // Where the focus goes as the person opens a list or goes back: into the one shown, or to the
  // item of the app's that opened the one left.
  const focusing = useRef<{ from?: Sidebar }>(undefined);
  const open = (to: Sidebar) => {
    // While a page opens, the sidebar is that page's to show once it is open.
    if (pending) return;
    const asked = ++opening.current;
    const show = () => {
      const now = drawn.current;
      if (asked !== opening.current || now.opened !== opened || now.shown === to) return;
      focusing.current = {};
      setList((then) => ({ ...then, shown: to }));
    };
    // What it draws of its own is in before it slides in, so it slides in whole; failing to
    // load, the shell's list of its pages slides in instead.
    if (to.draw && !loadedSidebar(to.draw)) loadSidebar(to.draw).then(show, show);
    else show();
  };
  const showApp = () => {
    opening.current++;
    setList((now) => ({ ...now, shown: undefined }));
  };
  const back = () => {
    focusing.current = { from: list.shown };
    showApp();
  };
  useLayoutEffect(() => {
    const to = focusing.current;
    focusing.current = undefined;
    const shown = drawer.current?.querySelector('.sidebar-panel:not([inert])');
    if (!to || !shown) return;
    // The item that opened it may not be listed, as for a sidebar a link opened: the first then.
    const opener =
      to.from && shown.querySelector<HTMLElement>(`[data-opens="${CSS.escape(to.from.id)}"]`);
    (opener || shown.querySelector<HTMLElement>('a[href], button, input'))?.focus({
      preventScroll: true,
    });
  }, [list.shown, drawer]);
  return { shown: list.shown, open, back, showApp };
}
