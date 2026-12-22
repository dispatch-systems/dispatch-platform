import { useEffect, useRef, useSyncExternalStore, type ReactNode } from 'react';
import { ArrowLeft, Ellipsis } from 'lucide-react';
import { useCoversBar } from '../../../core/shell/frontend/runtime/fills.js';
import { Popover } from '../../../core/shell/frontend/ui/index.js';

// The width under which a game's buttons would push its name out of the middle.
const NARROW = '(width < 1280px)';
const watch = (changed: () => void) => {
  const query = matchMedia(NARROW);
  query.addEventListener('change', changed);
  return () => query.removeEventListener('change', changed);
};

/** What a game offers, on a smaller screen: `opened` is told whether it is open, and that it no
 * longer is when it goes. */
function Menu({ opened, children }: { opened: (open: boolean) => void; children: ReactNode }) {
  const root = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const menu = root.current!;
    const toggled = () => opened(menu.querySelector('details')!.open);
    // A toggle event doesn't bubble.
    menu.addEventListener('toggle', toggled, true);
    return () => {
      menu.removeEventListener('toggle', toggled, true);
      opened(false);
    };
  }, [opened]);
  return (
    <div ref={root} className="games-menu">
      <Popover className="row-menu" label="More" trigger={<Ellipsis size={20} />} anchored>
        {children}
      </Popover>
    </div>
  );
}

/** An open game's heading: the way back to the library, its name in the middle, and what it
 * offers, in a menu on a smaller screen. Where the app has a bar it takes its place. */
export function Heading({
  title,
  game,
  contrast,
  close,
  menuOpened,
  children,
}: {
  title: ReactNode;
  game: string;
  /** The switch of a game with high contrast: before the rest, and last in the menu. */
  contrast?: ReactNode;
  close: () => void;
  /** Told as its menu opens and closes: the menu has the keyboard while it is open. */
  menuOpened: (open: boolean) => void;
  children: ReactNode;
}) {
  const narrow = useSyncExternalStore(watch, () => matchMedia(NARROW).matches);
  useCoversBar(true);
  return (
    <div className="games-heading">
      <button type="button" className="games-back" aria-label="Games" onClick={close}>
        <ArrowLeft size={16} />
        <span>Games</span>
      </button>
      <h1>{title}</h1>
      {narrow ? (
        <Menu opened={menuOpened}>
          {children}
          {contrast}
        </Menu>
      ) : (
        <div className="games-actions" data-game={game}>
          {contrast}
          {children}
        </div>
      )}
    </div>
  );
}
