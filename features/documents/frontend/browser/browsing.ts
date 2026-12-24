import { useSyncExternalStore } from 'react';
import { hashQuery } from '../../../../core/shell/frontend/runtime/navigation.js';
import type { DocumentsItem, FolderStep, NewKind } from '../../api/client.js';

// What the browser shows and how: its filters, what New makes, the folder the address names, the
// changes it shows before Google confirms them, and how a listing is overlaid with them.

export type Filter = 'all' | 'folders' | 'docs' | 'sheets' | 'slides' | 'uploads';
export const FILTERS: [Filter, string][] = [
  ['all', 'All'],
  ['folders', 'Folders'],
  ['docs', 'Docs'],
  ['sheets', 'Sheets'],
  ['slides', 'Slides'],
  ['uploads', 'Uploads'],
];
export const shown = (filter: Filter) => (item: DocumentsItem) => {
  switch (filter) {
    case 'all':
      return true;
    case 'folders':
      return item.kind === 'folder';
    case 'docs':
      return item.kind === 'doc';
    case 'sheets':
      return item.kind === 'sheet';
    case 'slides':
      return item.kind === 'slides';
    case 'uploads':
      return ['pdf', 'image', 'file'].includes(item.kind);
  }
};

export const NEW: [NewKind, string, string][] = [
  ['folder', 'Folder', 'Untitled folder'],
  ['doc', 'Google Doc', 'Untitled document'],
  ['sheet', 'Google Sheet', 'Untitled spreadsheet'],
  ['slides', 'Google Slides', 'Untitled presentation'],
];

/** The folder the address names, followed as it changes. */
export function useFolder() {
  return useSyncExternalStore(
    (changed) => {
      window.addEventListener('hashchange', changed);
      return () => window.removeEventListener('hashchange', changed);
    },
    () => hashQuery().get('folder') ?? undefined,
  );
}

export const LAYOUT = 'documents.layout';
export type Layout = 'list' | 'grid';

/** What the page is asked to do with an item. */
export type Asked =
  | { to: 'make'; kind: NewKind }
  | { to: 'rename'; item: DocumentsItem }
  | { to: 'move'; items: DocumentsItem[] }
  | { to: 'trash'; item: DocumentsItem };

/**
 * A change the page shows before the folder it's in is read again with it: made, uploaded,
 * renamed, moved or trashed in `folder`. Something being made has a stand-in's ID until Google
 * makes it; something moved goes `to` a folder, or the top. Once Google confirmed it, it shows
 * until a reading of the folder asked for after does, or a while, and a move counts in the cards
 * of the folders it left and went into until a reading after it (`counted`): one asked for after
 * the `moment` Google `confirmed` it.
 */
export type Pending = {
  key: string;
  folder?: string;
  change: 'made' | 'renamed' | 'moved' | 'trashed';
  item: DocumentsItem;
  to?: string;
  settled?: number;
  confirmed?: number;
  counted?: boolean;
};
const SETTLING_MS = 30_000;
/** Something Google moved, and the folder it was in: `null` for the top. */
export type Moved = { item: DocumentsItem; from: string | null };
/** What the page's own drags carry, beside a link: the IDs of what's dragged. */
export const CARRIED = 'application/x-dispatch-documents';
/** Whether `item` stands in for something Google is still making. */
export const making = (item: DocumentsItem) => item.id.startsWith('pending:');
/** How a row or card shows: dimmed while Google makes it, or once its file is gone. */
export const look = (item: DocumentsItem) =>
  making(item) ? ' documents-making' : item.unavailable ? ' documents-unavailable' : '';

/** Folders first, by name; then files, the most recently changed first: as the server sorts. */
function arranged(items: DocumentsItem[]) {
  const order = (a: string, b: string) => (a < b ? -1 : a > b ? 1 : 0);
  return [...items].sort(
    (a, b) =>
      Number(b.kind === 'folder') - Number(a.kind === 'folder') ||
      (a.kind === 'folder'
        ? order(a.name.toLowerCase(), b.name.toLowerCase())
        : order(b.modifiedAt, a.modifiedAt)) ||
      order(a.id, b.id),
  );
}
/** What a reading of a folder or a search answers with, and the `moment` it was asked for. */
export type Reading = { items: DocumentsItem[]; asked?: number };
/**
 * `pending`, once `read` comes: a change Google confirmed before the reading was asked for goes
 * once the reading shows it, or a while after, and a move stops counting in its folders' cards.
 * A reading asked for before Google confirmed a change may have been read before Google made it
 * or after, so it says nothing of it. `pending` itself when nothing changes.
 */
export function reconciled(
  pending: Pending[],
  read: Reading,
  folder: string | undefined,
  searching: boolean,
) {
  /** Whether the reading was asked for after Google confirmed `each`, so it may show it. */
  const answers = (each: Pending) =>
    Boolean(each.settled) && (read.asked ?? 0) >= (each.confirmed ?? 0);
  const shows = (each: Pending) => {
    const listed = read.items.find((item) => item.id === each.item.id);
    const inside = !searching && each.folder === folder;
    return (
      Date.now() - each.settled! > SETTLING_MS ||
      (each.change === 'renamed'
        ? listed?.name === each.item.name
        : each.change === 'made'
          ? inside && Boolean(listed)
          : each.change === 'moved'
            ? !searching && (each.to === folder ? Boolean(listed) : inside && !listed)
            : inside && !listed)
    );
  };
  let changed = false;
  const left = pending.flatMap((each, at) => {
    if (!answers(each)) return [each];
    // An item's name or place the reading shows ends the names or places it had before.
    const shown = pending
      .slice(at)
      .some(
        (later) =>
          later.item.id === each.item.id &&
          (later.change === 'renamed') === (each.change === 'renamed') &&
          answers(later) &&
          shows(later),
      );
    changed ||= shown || (each.change === 'moved' && !each.counted);
    if (shown) return [];
    return [each.change === 'moved' ? { ...each, counted: true } : each];
  });
  return changed ? left : pending;
}
/** What a folder or a search shows, with the changes it hasn't been read with yet. */
export function overlaid(
  items: DocumentsItem[],
  pending: Pending[],
  folder: string | undefined,
  searching: boolean,
) {
  const here = pending.filter((each) =>
    each.change === 'made' ? !searching && each.folder === folder : true,
  );
  if (!here.length) return items;
  // Where an item is and what it's named change apart: a rename leaves it where it was moved.
  const placed = (id: string) =>
    here.findLast(
      (each) => (each.change === 'moved' || each.change === 'trashed') && each.item.id === id,
    );
  const named = (id: string) =>
    here.findLast((each) => each.change === 'renamed' && each.item.id === id);
  // A folder's card counts what moved in or out of it until it's read again.
  const counted = (item: DocumentsItem) => {
    if (item.items === null) return item;
    const moved = here.filter((each) => each.change === 'moved' && !each.counted);
    const into = moved.filter((each) => each.to === item.id).length;
    const out = moved.filter((each) => each.folder === item.id).length;
    return into === out ? item : { ...item, items: Math.max(0, item.items + into - out) };
  };
  // What was made or moved here and no reading of the folder has yet.
  const arrived = here
    .filter(
      (each) =>
        !searching &&
        (each.change === 'made' || (each.change === 'moved' && each.to === folder)) &&
        !items.some((item) => item.id === each.item.id),
    )
    .map((each): [string, DocumentsItem] => [each.item.id, each.item]);
  const shown = [...new Map(arrived).values(), ...items].flatMap((item) => {
    const [place, name] = [placed(item.id), named(item.id)];
    if (place?.change === 'trashed') return [];
    // A search shows what moved where it went; a folder, only what's in it.
    if (place && !searching && place.to !== folder) return [];
    const change = name ?? place;
    if (!change) return [counted(item)];
    const { location } = (place ?? change).item;
    return [{ ...counted(item), name: change.item.name, location }];
  });
  return searching ? shown : arranged(shown);
}

/** The way to each folder the page has shown, so its path shows before the folder comes. */
export const trails = new Map<string, FolderStep[]>();
