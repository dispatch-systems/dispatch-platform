import { createContext, use, useLayoutEffect } from 'react';
import { Menu } from 'lucide-react';

/** The app's sidebar on a narrow screen, as the shell offers it to what it draws: how it opens,
 * whether a platform owner is viewing a DSP, which its button marks, and how a part of the page
 * says it holds the button, or no longer. */
export const AppMenu = createContext<
  { open: () => void; viewing: boolean; held: (part: object, holds: boolean) => void } | undefined
>(undefined);

/** Holds the button that opens the sidebar while this is drawn, as a page's heading does in the
 * place of the app's bar: said before the page is painted, so the bar's own goes at once, and
 * the button is never drawn twice, or not at all. */
export function useHoldsMenu() {
  const held = use(AppMenu)?.held;
  useLayoutEffect(() => {
    if (!held) return;
    const part = {};
    held(part, true);
    return () => held(part, false);
  }, [held]);
}

/** The button that opens the app's sidebar on a narrow screen: in the app's bar, or beside the
 * title of a page whose heading takes the bar's place. Outside the app, nothing. */
export function MenuButton() {
  const menu = use(AppMenu);
  return (
    menu && (
      <button className="mobile-menu icon-button" aria-label="Open navigation" onClick={menu.open}>
        <Menu size={20} />
        {menu.viewing && <span className="view-dot" aria-hidden="true" />}
      </button>
    )
  );
}
