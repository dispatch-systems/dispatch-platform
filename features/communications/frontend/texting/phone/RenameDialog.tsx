import { useRef, useState } from 'react';
import { useAction } from '../../../../../core/shell/frontend/runtime/useAction.js';
import { useSaveChanges } from '../../../../../core/shell/frontend/runtime/useSaveChanges.js';
import { Modal } from '../../../../../core/shell/frontend/ui/index.js';
import type { LinePhones } from '../../../api/client.js';
import type { PhoneRow } from '../../../api/index.js';

// Renaming one of the DSP's phones, as Dispatch or Station 2. A name changed and not saved is
// never just closed: Escape, the backdrop, the close button and Cancel ask "Save changes?" with
// only Save and Discard, as the role sheet does. Closing the browser tab drops it silently.

export function RenameDialog({
  phones,
  phone,
  onClose,
}: {
  phones: LinePhones;
  phone: PhoneRow;
  /** Closes it, told whether the phone was renamed. */
  onClose: (renamed: boolean) => void;
}) {
  const [name, setName] = useState(phone.name);
  const rename = useAction(() => phones.rename(phone.id, name.trim()), {
    success: 'Phone renamed',
  });
  // Whether a save went through, so closing after it has the card read the phones again.
  const renamed = useRef(false);
  const save = async () => {
    const saved = await rename.run();
    if (saved) renamed.current = true;
    return saved;
  };
  const { leave, asking } = useSaveChanges({
    dirty: name.trim() !== phone.name,
    saveable: !rename.busy && Boolean(name.trim()),
    save,
  });
  const close = () => leave(() => onClose(renamed.current));
  return (
    <Modal title="Rename phone" onClose={close}>
      <form
        onSubmit={async (event) => {
          event.preventDefault();
          if (await save()) onClose(true);
        }}
      >
        <label className="field">
          <span>Name</span>
          <input
            value={name}
            maxLength={60}
            required
            onChange={(event) => setName(event.target.value)}
          />
        </label>
        <div className="form-actions">
          <button type="button" onClick={close}>
            Cancel
          </button>
          <button className="primary" disabled={rename.busy || !name.trim()}>
            Save
          </button>
        </div>
      </form>
      {asking}
    </Modal>
  );
}
