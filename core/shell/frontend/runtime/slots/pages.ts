import type { ComponentType, ReactNode } from 'react';
import type { LucideIcon } from 'lucide-react';
import type {
  DspView,
  Permission,
  SessionView,
  SidebarArrangement,
} from '../../../../accounts/api/index.js';
import type { Feature } from '../../../../tenancy/api/index.js';
import { hasFeature } from '../features.js';
import { manifests } from './installed.js';
import type { PrefetchRead } from '../prefetch-types.js';

// The pages slot: an owner's pages, inside a DSP or outside, and which of them a DSP opens on,
// draws Settings, or saves a DSP's profile, and the sidebars of pages that list some of them.

/** Every page inside a DSP, by id. Each owner's feature.ts adds its own by declaration merging. */
export interface DspPages {}
/** Every page outside a DSP, by id, added the same way. */
export interface PlatformPages {}
export type DspRouteId = Extract<keyof DspPages, string>;
export type PlatformRouteId = Extract<keyof PlatformPages, string>;

/** Who is asking: the session, and inside a DSP its admitted view. */
export type Access = { session: SessionView; view?: DspView };
export type PageContext = { session: SessionView };
export type DspPageContext = PageContext & { view: DspView; reopen: () => Promise<void> };
/** What a page's prefetch hook may do: warm its primary data before the page mounts. */
export type RoutePrefetch = {
  session?: SessionView;
  /** Read now, at high priority, rather than queue a warmup. */
  immediate: boolean;
  /** Warms these reads for the page. */
  warm: (reads: PrefetchRead[]) => void;
};

type Page<Context> = {
  /** The page's name in the sidebar and the document title. */
  label: string;
  /**
   * The item it is under: a page, highlighted while this one is open, or a sidebar of pages
   * (`sidebars`), which lists it in place of the app's. A page under a page of a sidebar's, as
   * a page of detail is, shows that sidebar too. The sidebar may be another owner's, as
   * Settings' is for a feature's page it lists under Features (`parent: 'settings'`).
   */
  parent?: string;
  icon?: LucideIcon;
  /**
   * Drawn beside its name in the sidebar, as a count of what waits there; `active` while the
   * page is open. It loads on its own once the sidebar is drawn, which never waits for it.
   */
  badge?: { load: () => Promise<ComponentType<{ active: boolean }>> };
  /** Whether a sidebar lists the page: the app's, or the sidebar of pages it is under. */
  nav: boolean | ((access: Access) => boolean);
  /** Who may open the page; omitted means everyone in the scope. */
  permission?: (access: Access) => boolean;
  /** The feature the page belongs to; a DSP without it has no such page. */
  feature?: Feature;
  /** Loads the page's code, and with access what the page opens on. */
  preload: (access?: Access) => Promise<unknown>;
  render: (context: Context) => ReactNode;
};
export type DspRoute = Page<DspPageContext> & {
  id: DspRouteId;
  scope: 'dsp';
  /** A page rendered before, whose admitted data is cached, may commit before the next paint. */
  ready?: (view: DspView) => boolean;
  /** Whether opening the DSP again returns here, as to the last page open; omitted, it does. */
  remembered?: boolean;
  /**
   * The addresses it was once at, each a page and its query, as `settings?tab=x` for a tab of
   * Settings it was: a link to one opens this page. Each is kept as long as such links last.
   */
  formerly?: readonly string[];
  /** Whether a DSP opens here when it has no last page to return to; one page at most does. */
  landing?: boolean;
  /**
   * Whether it fills the window below the app's bars, its parts scrolling within it, as a
   * conversation does, so the page itself never scrolls. A page filling it only at times, as on
   * one of its tabs, calls `useFillsWindow` there instead.
   */
  fills?: boolean;
  /** Whether the page draws a DSP's Settings, every owner's sections of it; one at most does. */
  hostsSettings?: boolean;
  /**
   * Draws the tabs other owners add to it among its own, with `usePageTabs`; the app draws
   * them above any other page.
   */
  tabs?: boolean;
  /** Called only for the admitted view. */
  prefetch?: (prefetch: RoutePrefetch & { view: DspView }) => void;
};
/**
 * A sidebar of pages, an owner's own: an item of the app's sidebar, where the first of its pages
 * would be listed, that slides in a list of the pages under it (each naming it its `parent`) in
 * place of the app's, the page open staying open. Opening one of them opens it; its way back
 * slides the app's sidebar in again. The shell draws the list, the way back and its name atop
 * it, unless it draws its own (`draw`), as Settings draws its search and its groups. A page
 * under it that it doesn't list (`nav`), as one a link opens, still shows it as it opens.
 */
export type Sidebar = {
  /** Its id, which the pages under it name as their `parent`. */
  id: string;
  scope: Route['scope'];
  /** Its name, on its item and atop its list. */
  label: string;
  icon?: LucideIcon;
  /**
   * What it draws in place of the shell's list: `SidebarHead` atop it, with its name and
   * `back`, and what it lists. It fills the sidebar under the app's name, above the account,
   * scrolling its own parts. Sliding out, it keeps the props it had, and what it reads
   * elsewhere should hold too, as Settings keeps the page the address named. Its code loads as
   * its item is pointed at, or as a page under it opens.
   */
  draw?: { load: () => Promise<ComponentType<SidebarProps>> };
};
/** What a sidebar of pages that draws its own is drawn with. */
export type SidebarProps = Access & {
  /**
   * The DSP open, whether or not its view is admitted yet, for links drawn before it is; none
   * outside one.
   */
  dspId?: string;
  /** The page open, under the sidebar or not: opening the sidebar keeps it open. */
  page: string;
  /** Slides the app's sidebar in again, keeping the page open: what its way back does. */
  back: () => void;
  /** Closes the sidebar where it opens over the page, on a narrow screen, as a link in it does. */
  close: () => void;
};
export type PlatformRoute = Page<PageContext> & {
  id: PlatformRouteId;
  scope: 'platform';
  /** The page the sidebar lists it after, one an owner listed before its own declares. */
  after?: PlatformRouteId;
  /**
   * Whether signing in at a link to it, one with a query, stays there, as for an app asking
   * to connect; else signing in opens the platform's first page.
   */
  linked?: boolean;
  /** Called only while no DSP view is admitted. */
  prefetch?: (prefetch: RoutePrefetch) => void;
};
export type Route = DspRoute | PlatformRoute;

declare module './installed.js' {
  interface FrontendFeature {
    /** A stand-alone page opened by a private link, before loading an account. */
    publicPage?: { prefix: string; render: (token: string) => ReactNode };
    /** Its pages, in sidebar order. */
    routes?: readonly Route[];
    /** Its sidebars of pages, each an item of the app's sidebar listing the pages under it. */
    sidebars?: readonly Sidebar[];
    /**
     * Its icon where none of its pages shows one, as for its page of Settings when it has no
     * page in the sidebar, and for its switch on the DSPs page.
     */
    icon?: LucideIcon;
    /**
     * Who may save a DSP's profile, and the route it serves that saves it, when the owner saves
     * it: opening a DSP that has none asks them for it. One owner at most says so; without one,
     * nobody is asked.
     */
    dspSetup?: { permission: Permission; save: string };
    /**
     * Its DSP pages that are pages of Settings now, each by its id with the page of Settings
     * it is (`?tab=`): a link to one opens that page, with the rest of the link's query.
     */
    movedToSettings?: Readonly<Record<string, string>>;
  }
}

/** The installed page at an address. */
export function routeOf(scope: 'dsp', page: string): DspRoute | undefined;
export function routeOf(scope: 'platform', page: string): PlatformRoute | undefined;
export function routeOf(scope: Route['scope'], page: string): Route | undefined;
export function routeOf(scope: Route['scope'], page: string): Route | undefined {
  for (const feature of manifests())
    for (const route of feature.routes ?? [])
      if (route.scope === scope && route.id === page) return route;
  return undefined;
}

/** The DSP page that says so, the first listed if more do. */
function dspPage(says: (route: DspRoute) => boolean | undefined) {
  for (const feature of manifests())
    for (const route of feature.routes ?? [])
      if (route.scope === 'dsp' && says(route)) return route.id;
  return undefined;
}
/** The page a DSP opens on, as a feature declares it; none without one. */
export const landingPage = () => dspPage((route) => route.landing);
/** The page that draws a DSP's Settings, as a feature declares it; none without one. */
export const settingsPage = () => dspPage((route) => route.hostsSettings);
/**
 * Where a link to `page` with `query` leads now, if a page was once there: the DSP page, and
 * the query it opens with, for a page of Settings its `tab` and the rest of the link's.
 */
export function movedTo(
  page: string,
  query: URLSearchParams,
): { page: DspRouteId; query?: Record<string, string> } | undefined {
  let carried: Record<string, string> | undefined;
  const formerly = dspPage((route) =>
    route.formerly?.some((address) => {
      const [at, asked] = address.split('?');
      const matched = new URLSearchParams(asked);
      if (at === page && [...matched].every(([key, value]) => query.get(key) === value)) {
        const rest = [...query].filter(([key]) => !matched.has(key));
        if (rest.length) carried = Object.fromEntries(rest);
        return true;
      }
      return false;
    }),
  );
  if (formerly) return carried ? { page: formerly, query: carried } : { page: formerly };
  const host = settingsPage();
  const tab = manifests().find((feature) => feature.movedToSettings?.[page])?.movedToSettings?.[
    page
  ];
  if (!host || !tab) return undefined;
  const rest = [...query].filter(([key]) => key !== 'tab');
  return { page: host, query: Object.fromEntries([['tab', tab], ...rest]) };
}

/** The installed sidebar of pages with the id. */
function sidebarNamed(scope: Route['scope'], id: string) {
  for (const feature of manifests())
    for (const sidebar of feature.sidebars ?? [])
      if (sidebar.scope === scope && sidebar.id === id) return sidebar;
  return undefined;
}
/**
 * The sidebar of pages `page` is under, if it is under one: its `parent`, or its parent's, as a
 * page of detail is under a page of the sidebar's.
 */
export function pageSidebar(scope: Route['scope'], page: string) {
  const parent = routeOf(scope, page)?.parent;
  if (!parent) return undefined;
  const above = routeOf(scope, parent)?.parent;
  return sidebarNamed(scope, parent) ?? (above ? sidebarNamed(scope, above) : undefined);
}
/** Whether a sidebar lists the page for `access`: the app's, or the one it is under. */
export const listed = (route: Route, access: Access) =>
  (typeof route.nav === 'function' ? route.nav(access) : route.nav) &&
  (!route.permission || route.permission(access));
/**
 * The items of the app's sidebar for `access`, from `pages` in their order: each page it lists,
 * but those under a sidebar of pages, which is listed in their place, once, with them: where its
 * own page is, the one sharing its id, which leads its pages, or else where the first is. So a
 * page another owner puts under it never moves it. A sidebar none of whose pages it lists is left
 * out.
 */
export function sidebarItems<P extends Route>(
  scope: Route['scope'],
  access: Access,
  pages: readonly P[],
) {
  type Listing = { sidebar: Sidebar; pages: P[] };
  const shown = pages
    .filter((page) => page.scope === scope && listed(page, access))
    .map((page) => ({ page, sidebar: pageSidebar(scope, page.id) }));
  const listings = new Map<Sidebar, Listing>();
  for (const { page, sidebar } of shown) {
    if (!sidebar) continue;
    const listing = listings.get(sidebar) ?? { sidebar, pages: [] };
    if (page.id === sidebar.id) listing.pages.unshift(page);
    else listing.pages.push(page);
    listings.set(sidebar, listing);
  }
  return shown.flatMap(({ page, sidebar }): (P | Listing)[] => {
    if (!sidebar) return [page];
    const listing = listings.get(sidebar)!;
    return listing.pages[0] === page ? [listing] : [];
  });
}
/**
 * `ids`, and each of `among` they lack, put after the nearest before it in `among` that they
 * have, or first when none is.
 */
function placing(ids: readonly string[], among: readonly string[]) {
  const placed = [...ids];
  among.forEach((id, at) => {
    if (placed.includes(id)) return;
    const before = among.slice(0, at).findLast((each) => placed.includes(each));
    placed.splice(before === undefined ? 0 : placed.indexOf(before) + 1, 0, id);
  });
  return placed;
}
/** The item of a DSP's sidebar that lists `page`: its own, or that of the sidebar it is under. */
const itemOf = (page: DspRouteId | undefined) => page && (pageSidebar('dsp', page)?.id ?? page);
/**
 * The items of a DSP's sidebar a member neither moves nor hides: the page the DSP opens on,
 * kept before the rest, and Settings, kept after them.
 */
export const keptItems = () => ({ first: itemOf(landingPage()), last: itemOf(settingsPage()) });
/**
 * The app's sidebar as a member arranged it. `items` are in the app's order: the ones `kept`
 * names stay `first` and `last`, and the rest are `movable`, in the member's order, the hidden
 * ones among them; one the member never placed, as a page a release added, follows the item it
 * follows in the app's order.
 */
export function arranged<T extends { id: string }>(
  items: readonly T[],
  kept: { first?: string; last?: string },
  { order }: SidebarArrangement,
) {
  const first = items.find((item) => item.id === kept.first);
  const last = items.find((item) => item.id === kept.last);
  const movable = new Map(
    items.filter((item) => item !== first && item !== last).map((item) => [item.id, item]),
  );
  const theirs = [...new Set(order)].filter((id) => movable.has(id));
  return {
    first,
    movable: placing(theirs, [...movable.keys()]).map((id) => movable.get(id)!),
    last,
  };
}
/** The sidebar of a member who never arranged it: the app's own. */
export const unarranged: SidebarArrangement = { order: [], hidden: [] };
/**
 * `kept` with the listed item `id` moved just after the listed item `after`, or first without
 * one, among the items a member has now, `ids` in their order: the hidden keep their places, and
 * an item `kept` names that they haven't now, as a page of a feature switched off, stays where
 * it was. Each change of theirs is made on what is kept when it's saved, so it changes only what
 * they changed.
 */
export function moved(
  kept: SidebarArrangement,
  ids: readonly string[],
  id: string,
  after?: string,
) {
  const listed = ids.filter((each) => each !== id && !kept.hidden.includes(each));
  listed.splice(after === undefined ? 0 : listed.indexOf(after) + 1, 0, id);
  let next = 0;
  const order = ids.map((each) => (kept.hidden.includes(each) ? each : listed[next++]!));
  return { order: placing(order, kept.order), hidden: kept.hidden };
}
/** `kept` with `id` hidden, or listed again. */
export const hiding = (kept: SidebarArrangement, id: string, hidden: boolean) => ({
  order: kept.order,
  hidden: [...kept.hidden.filter((each) => each !== id), ...(hidden ? [id] : [])],
});
/**
 * The pages a sidebar of pages that draws its own lists for `access` beside its own, as Settings
 * lists a feature's page among its pages: those naming it their `parent` but its own page, the one
 * sharing its id, while the DSP has their feature, in the order their owners are listed. It lists
 * each as the app's sidebar would, by its icon, its name and its badge, and opens it at its own
 * address.
 */
export function pagesUnder(sidebar: string, access: Access & { view: DspView }) {
  return manifests().flatMap((owner) =>
    (owner.routes ?? []).filter(
      (route): route is DspRoute =>
        route.scope === 'dsp' &&
        route.parent === sidebar &&
        route.id !== sidebar &&
        (!route.feature || hasFeature(access.view, route.feature)) &&
        listed(route, access),
    ),
  );
}
type Drawing = NonNullable<Sidebar['draw']>;
const drawings = new WeakMap<Drawing, ComponentType<SidebarProps>>();
/**
 * Loads what a sidebar of pages draws of its own; once in, `loadedSidebar` answers it, so the
 * sidebar draws as it slides in.
 */
export const loadSidebar = (drawing: Drawing) =>
  drawing.load().then((drawn) => {
    drawings.set(drawing, drawn);
    return drawn;
  });
export const loadedSidebar = (drawing: Drawing) => drawings.get(drawing);

/**
 * Where an owner is listed among those installed, as the app lists them, the features in their
 * places: none for one not installed. A feature's switch's id is its owner's name.
 */
export const ownerPlace = (name: string) => {
  const at = manifests().findIndex((owner) => owner.name === name);
  return at < 0 ? undefined : at;
};
/**
 * A feature's icon: that of the first of its DSP pages with one in the sidebar, else the one its
 * manifest gives (its switch's id is its owner's name).
 */
export function featureIcon(feature: string) {
  for (const owner of manifests())
    for (const route of owner.routes ?? [])
      if (route.scope === 'dsp' && route.feature === feature && route.icon) return route.icon;
  return manifests().find((owner) => owner.name === feature)?.icon;
}

/** Who may save a DSP's profile when it is first opened, and where, as the owner that saves it says. */
export const dspSetup = () => manifests().find((feature) => feature.dspSetup)?.dspSetup;
