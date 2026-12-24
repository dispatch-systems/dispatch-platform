import { useFeedback } from '../../../../core/shell/frontend/runtime/feedback.js';
import {
  createItem,
  foldersChanged,
  moveItem,
  renameItem,
  trashItem,
  type DocumentsItem,
  type NewKind,
} from '../../api/client.js';
import { kindLabel } from '../items.js';
import type { Place } from '../Moving.js';
import { trails, type Moved, type Pending } from './browsing.js';
import type { usePending } from './usePending.js';

/**
 * What the page does to the items of `folder`: each change shows at once among `changes`, and
 * goes again if Google refuses it. Moving lets go of the selection with `clearSelection`.
 */
export function useItemChanges(
  folder: string | undefined,
  changes: ReturnType<typeof usePending>,
  clearSelection: () => void,
) {
  const { perform, notify } = useFeedback();
  /**
   * Shows `change`, and returns what sends it: `send` answers with the item as Google has it,
   * when that differs from the one shown.
   */
  const optimistic = (
    change: Omit<Pending, 'key'>,
    send: () => Promise<DocumentsItem | undefined>,
  ) => {
    const key = changes.show(change);
    return async () => {
      try {
        changes.settle(key, await send());
      } catch (error) {
        changes.drop(key);
        throw error;
      }
    };
  };
  const make = (kind: NewKind, title: string) => {
    // A tab opened by the click itself, so no popup blocker stops it; it goes to the file once
    // Google has made it.
    const tab = kind === 'folder' ? null : window.open('about:blank', '_blank');
    const item: DocumentsItem = {
      id: changes.standIn(),
      name: title,
      kind,
      size: null,
      modifiedAt: new Date().toISOString(),
      modifiedBy: null,
      addedBy: null,
      items: kind === 'folder' ? 0 : null,
      url: '',
      location: null,
      thumbnail: null,
      extension: null,
      shortcut: false,
      unavailable: false,
    };
    const send = optimistic({ folder, change: 'made', item }, async () => {
      try {
        const made = await createItem(folder, kind, title);
        if (tab) tab.location.href = made.url;
        return made;
      } catch (error) {
        tab?.close();
        throw error;
      }
    });
    void perform(send, `${kindLabel(kind)} created`);
  };
  const rename = (item: DocumentsItem, title: string) => {
    const send = optimistic({ folder, change: 'renamed', item: { ...item, name: title } }, () =>
      renameItem(item.id, title),
    );
    void perform(send, 'Renamed');
  };
  const trash = (item: DocumentsItem) => {
    const send = optimistic({ folder, change: 'trashed', item }, async () => {
      await trashItem(item.id);
      return undefined;
    });
    void perform(send, 'Moved to the trash');
  };
  /**
   * Moves `items` out of `from` into `to`, one at a time, as Google takes them; Undo takes each
   * back to the folder it was in.
   */
  const relocate = (
    moving: DocumentsItem[],
    to: Place,
    from: string | undefined,
    undoing: boolean,
  ) => {
    const location = to.id ? to.name : null;
    const moved: Moved[] = [];
    const sends = moving.map((item) =>
      optimistic(
        { folder: from, change: 'moved', item: { ...item, location }, to: to.id },
        async () => {
          const answer = await moveItem(item.id, to.id);
          moved.push({ item, from: answer.from });
          return undefined;
        },
      ),
    );
    clearSelection();
    void perform(async () => {
      let failed: unknown;
      for (const send of sends) {
        try {
          await send();
        } catch (error) {
          failed ??= error;
        }
      }
      if (moved.length) {
        foldersChanged();
        if (undoing) notify('Move undone');
        else notify(`Moved to ${to.name}`, { label: 'Undo', run: () => undo(moved, to) });
      }
      if (failed instanceof Error) throw failed;
      if (failed) throw new Error('The move did not finish.');
    });
  };
  const undo = (moved: Moved[], to: Place) => {
    const back = new Map<string | null, DocumentsItem[]>();
    for (const { item, from } of moved) back.set(from, [...(back.get(from) ?? []), item]);
    for (const [from, group] of back) {
      // A search names the folder each was in; a folder, the one it is.
      const name = from
        ? (trails.get(from)?.at(-1)?.name ?? group[0]!.location ?? '')
        : 'Documents';
      relocate(group, { id: from ?? undefined, name }, to.id, true);
    }
  };
  const move = (moving: DocumentsItem[], to: Place) => relocate(moving, to, folder, false);
  return { make, rename, trash, move };
}
