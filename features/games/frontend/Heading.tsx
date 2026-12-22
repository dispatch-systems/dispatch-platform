import { useSyncExternalStore, type MouseEvent, type ReactNode } from 'react';
import { ArrowLeft, Ellipsis } from 'lucide-react';
import { useCoversBar } from '../../../core/shell/frontend/runtime/fills.js';
import { Header, Popover } from '../../../core/shell/frontend/ui/index.js';

// The width under which the app has its own bar, and no sidebar (shell.css).
const NARROW = '(max-width: 980px)';
const watch = (changed: () => void) => {
  const query = matchMedia(NARROW);
  query.addEventListener('change', changed);
  return () => query.removeEventListener('change', changed);
};

// A mouse click up here leaves physical typing in the game's frame.
const keepTyping = (event: MouseEvent) => event.preventDefault();

/** An open game's heading: the way back to the library, its name, and what it offers. On a
 * narrow screen it takes the place of the app's bar, what the game offers in a menu. */
export function Heading({
  title,
  game,
  contrast,
  close,
  children,
}: {
  title: ReactNode;
  game: string;
  /** The switch of a game with high contrast: before the rest, and last in the menu. */
  contrast?: ReactNode;
  close: () => void;
  children: ReactNode;
}) {
  const narrow = useSyncExternalStore(watch, () => matchMedia(NARROW).matches);
  useCoversBar(narrow);
  return (
    <div className="games-heading">
      <button type="button" className="text-button games-back" onClick={close}>
        <ArrowLeft size={16} />
        Games
      </button>
      {narrow ? (
        <>
          <h1>{title}</h1>
          <div className="games-menu" onMouseDown={keepTyping}>
            <Popover className="row-menu" label="More" trigger={<Ellipsis size={20} />} anchored>
              {children}
              {contrast}
            </Popover>
          </div>
        </>
      ) : (
        <Header title={title}>
          <div className="games-actions" data-game={game} onMouseDown={keepTyping}>
            {contrast}
            {children}
          </div>
        </Header>
      )}
    </div>
  );
}
