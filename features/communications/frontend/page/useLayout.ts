import { useLayoutEffect, useState, type RefObject } from 'react';

// How the page is laid out at its own width, the same widths communications.css's container
// queries go by: one pane at a time on a phone or a narrow window, the list beside the
// conversation, drawn as on a phone while it's as narrow, and on a page wide enough for the list, the profile and the conversation
// between them (`dockAt`, display.ts), the profile, open, beside the conversation too.

/** Narrower than this, one pane at a time. An iPhone Duo open and upright, 669px, has two. */
export const BESIDE = 620;
/** Narrower than this, the conversation beside the list is drawn as on a phone: a 1024px window,
 * with the app's sidebar, has room for its own. */
const ROOMY = 680;

export type Layout = 'phone' | 'narrow' | 'beside' | 'docked';

/** The layout at `page`'s width, as it changes, docking from `dockAt`; none until it's measured. */
export function useLayout(page: RefObject<HTMLElement | null>, dockAt: number) {
  // The layout is kept, not the width, so a resize draws the page again only as it crosses one.
  const [layout, setLayout] = useState<Layout>();
  useLayoutEffect(() => {
    const element = page.current;
    if (!element) return;
    const observer = new ResizeObserver(([entry]) => {
      const { width } = entry!.contentRect;
      setLayout(
        width < BESIDE ? 'phone' : width < ROOMY ? 'narrow' : width < dockAt ? 'beside' : 'docked',
      );
    });
    observer.observe(element);
    return () => observer.disconnect();
  }, [page, dockAt]);
  return layout;
}
