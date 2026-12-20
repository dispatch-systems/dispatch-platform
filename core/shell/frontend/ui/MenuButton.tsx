import { createContext, use } from 'react';
import { Menu } from 'lucide-react';

/** The app's sidebar on a narrow screen, as the shell offers it to what it draws: how it opens,
 * and whether a platform owner is viewing a DSP, which its button marks. */
export const AppMenu = createContext<{ open: () => void; viewing: boolean } | undefined>(undefined);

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
