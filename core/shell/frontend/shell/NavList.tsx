import { useEffect, useState, type ReactNode } from 'react';
import type { LucideIcon } from 'lucide-react';
import { PageBadge } from '../ui/PageBadge.js';
import { dspHash, platformHash } from '../runtime/navigation.js';
import {
  loadedSidebar,
  loadSidebar,
  type DspRouteId,
  type PlatformRouteId,
  type Route,
  type Sidebar,
  type SidebarProps,
} from '../runtime/slots.js';

type Badge = NonNullable<Route['badge']>;
/**
 * An item of a sidebar's list: a page, or in the app's, a sidebar of pages, which opens in place
 * of the app's with the pages it lists.
 */
export type NavItem = {
  id: string;
  label: string;
  icon?: LucideIcon;
  badge?: Badge;
  /** Warms what opening it needs, as it is pointed at. */
  preload: () => Promise<unknown>;
  sidebar?: Sidebar;
  pages?: readonly NavItem[];
};

/**
 * A sidebar's list, `current` highlighted: a link to each page, and in the app's (`open`) a
 * button for each sidebar of pages, which opens it. Following a link closes the sidebar where it
 * opens over the page (`close`). The app's sets its item `apart` from the rest, below them.
 */
export function NavList({
  label,
  items,
  current,
  apart,
  dspId,
  open,
  close,
}: {
  label: string;
  items: readonly NavItem[];
  current: string;
  apart?: string;
  dspId?: string;
  open?: (sidebar: Sidebar) => void;
  close: () => void;
}) {
  return (
    <nav className={open ? 'nav-list app-pages' : 'nav-list'} aria-label={label}>
      {items.map(({ id, label: itemLabel, icon: Icon, badge, preload, sidebar }) => {
        const warm = () => void preload().catch(() => undefined);
        const item = {
          className: id === apart ? 'nav-item nav-apart' : 'nav-item',
          'aria-current': current === id ? ('page' as const) : undefined,
          onPointerEnter: warm,
          onPointerDown: warm,
          onFocus: warm,
        };
        const named = (
          <>
            {Icon && <Icon aria-hidden="true" />}
            <span>{itemLabel}</span>
            {badge && <PageBadge badge={badge} active={current === id} />}
          </>
        );
        return sidebar && open ? (
          <button key={id} type="button" data-opens={id} onClick={() => open(sidebar)} {...item}>
            {named}
          </button>
        ) : (
          <a
            key={id}
            href={dspId ? dspHash(dspId, id as DspRouteId) : platformHash(id as PlatformRouteId)}
            onClick={close}
            {...item}
          >
            {named}
          </a>
        );
      })}
    </nav>
  );
}

type Drawing = NonNullable<Sidebar['draw']>;
/**
 * What a sidebar of pages draws of its own, once its code is in, as it is when it opens: its
 * head while it loads (`loading`), and the shell's list of its pages if it fails to (`fallback`).
 */
export function DrawnSidebar({
  drawing,
  loading,
  fallback,
  ...props
}: SidebarProps & { drawing: Drawing; loading: ReactNode; fallback: ReactNode }) {
  const [loaded, setLoaded] = useState(() => ({
    of: drawing,
    Drawn: loadedSidebar(drawing),
    failed: false,
  }));
  const ours = loaded.of === drawing;
  useEffect(() => {
    if (ours && loaded.Drawn) return;
    let live = true;
    loadSidebar(drawing).then(
      (Drawn) => live && setLoaded({ of: drawing, Drawn, failed: false }),
      () => live && setLoaded({ of: drawing, Drawn: undefined, failed: true }),
    );
    return () => {
      live = false;
    };
  }, [drawing, ours, loaded.Drawn]);
  const { Drawn } = loaded;
  if (ours && Drawn) return <Drawn {...props} />;
  return ours && loaded.failed ? fallback : loading;
}
