import { useState } from 'react';
import { ConfirmDialog, Modal } from '../../../../core/shell/frontend/ui/index.js';
import type { DocumentsItem, FolderStep } from '../../api/client.js';
import { MoveTo } from '../Moving.js';
import { NEW, type Asked } from './browsing.js';
import type { useItemChanges } from './useItemChanges.js';

/**
/**
 * Asks for a name, to make something or rename it: a file's `extension` stays, unshown. It
 * closes as the name is given; the page shows the change while Google makes it.
 */
function Naming({
  title,
  initial,
  extension = '',
  confirm,
  save,
  done,
}: {
  title: string;
  initial: string;
  extension?: string;
  confirm: string;
  save: (name: string) => void;
  done: () => void;
}) {
  const [name, setName] = useState(initial);
  return (
    <Modal title={title} onClose={done} initialFocus="input">
      <form
        onSubmit={(event) => {
          event.preventDefault();
          save(name.trim() + extension);
          done();
        }}
      >
        <label>
          Name
          <input
            value={name}
            maxLength={200 - extension.length}
            required
            onChange={(event) => setName(event.target.value)}
            onFocus={(event) => event.target.select()}
          />
        </label>
        <div className="form-actions">
          <button type="button" onClick={done}>
            Cancel
          </button>
          <button className="primary" disabled={!name.trim()}>
            {confirm}
          </button>
        </div>
      </form>
    </Modal>
  );
}

function Trash({
  item,
  done,
  trash,
}: {
  item: DocumentsItem;
  done: () => void;
  trash: () => void;
}) {
  return (
    <ConfirmDialog
      title={`Move ${item.name} to the trash?`}
      confirm="Move to trash"
      tone="danger"
      onConfirm={() => {
        trash();
        done();
      }}
      onCancel={done}
    >
      {item.kind === 'folder'
        ? 'It and everything in it go to the trash of the Google account that holds Documents, for 30 days. Its owner can restore them from Google Drive.'
        : 'It goes to the trash of the Google account that holds Documents, for 30 days. Its owner can restore it from Google Drive.'}
    </ConfirmDialog>
  );
}

/**
 * The dialog for what the page is `asked` to do with an item, which makes its change. `path` is
 * the way to the folder open, and `from` the folder items move out of, `null` for the top; a
 * search has none.
 */
export function Dialogs({
  asked,
  done,
  path,
  from,
  changes,
}: {
  asked?: Asked;
  done: () => void;
  path: FolderStep[];
  from?: string | null;
  changes: ReturnType<typeof useItemChanges>;
}) {
  return (
    <>
      {asked?.to === 'make' && (
        <Naming
          title={`New ${NEW.find(([kind]) => kind === asked.kind)![1]}`}
          initial={NEW.find(([kind]) => kind === asked.kind)![2]}
          confirm="Create"
          done={done}
          save={(name) => changes.make(asked.kind, name)}
        />
      )}
      {asked?.to === 'rename' && (
        <Naming
          title={`Rename ${asked.item.kind === 'folder' ? 'folder' : 'file'}`}
          initial={asked.item.name.slice(
            0,
            asked.item.name.length - (asked.item.extension ?? '').length,
          )}
          extension={asked.item.extension ?? ''}
          confirm="Rename"
          done={done}
          save={(name) => changes.rename(asked.item, name)}
        />
      )}
      {asked?.to === 'move' && (
        <MoveTo
          items={asked.items}
          path={path}
          from={from}
          move={(to) => changes.move(asked.items, to)}
          done={done}
        />
      )}
      {asked?.to === 'trash' && (
        <Trash item={asked.item} done={done} trash={() => changes.trash(asked.item)} />
      )}
    </>
  );
}
