import { useState, type ReactNode } from 'react';
import { Modal } from './Modal.js';

/**
 * Asks before an editor with unsaved changes closes, or the page it's on moves on, offering
 * Discard or Save and nothing else: Escape and a press outside it do nothing. Once Save is
 * chosen, neither may be chosen again until the save ends; a save that fails closes it alone
 * (`stay`), back to the edits.
 */
export function SaveChangesDialog({
  children,
  saveable,
  discard,
  save,
  stay,
  above = false,
}: {
  /** What has the changes, where it says. */
  children?: ReactNode;
  /** Whether Save may be chosen now. */
  saveable: boolean;
  discard: () => void;
  /** Saves the changes; whether they were. */
  save: () => Promise<boolean>;
  stay: () => void;
  /** Shown over any other dialog or sheet open, as it is when the page itself asks. */
  above?: boolean;
}) {
  const [saving, setSaving] = useState(false);
  return (
    <Modal title="Save changes?" dismissible={false} onClose={() => {}} above={above}>
      {children && <p>{children}</p>}
      <div className="form-actions">
        <button type="button" disabled={saving} onClick={discard}>
          Discard changes
        </button>
        <button
          type="button"
          className="primary"
          disabled={!saveable || saving}
          onClick={async () => {
            setSaving(true);
            const saved = await save().finally(() => setSaving(false));
            if (!saved) stay();
          }}
        >
          Save changes
        </button>
      </div>
    </Modal>
  );
}
