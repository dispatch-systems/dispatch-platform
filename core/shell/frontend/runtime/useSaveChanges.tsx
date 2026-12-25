import { useState } from 'react';
import { SaveChangesDialog } from '../ui/SaveChangesDialog.js';
import { useKeepUnsaved } from './browser-update.js';
import type { Leave } from './leave.js';

/** An editor's unsaved changes, as `useSaveChanges` asks about them. */
export type Changes = {
  /** The sentence the question shows, where it shows one: "This role has unsaved changes." */
  sentence?: string;
  /** Whether there are any. */
  dirty: boolean;
  /** Whether Save may be chosen: they may be saved as they are. */
  saveable: boolean;
  /** Saves them; whether leaving then goes on, as it doesn't where the save failed. */
  save: () => Promise<boolean>;
  /** Drops what is kept of them outside the editor, as the member discards them. */
  discard?: () => void;
};

/**
 * An editor's unsaved changes, kept until the member saves or discards them, as the editor's own
 * controls leave it through `leave`. With none, it goes on at once; with some, `asking`, drawn
 * while it asks, has the member Save or Discard them first. Discard goes on, and so does Save
 * once `save` lets it. While there are some, no update reloads the page, and the browser asks
 * before its tab closes or reloads. An editor the page asks before it moves on uses
 * `useUnsavedEdits`, unless it has more to do as it is left: it then calls `useLeaveGuard` itself.
 */
export function useSaveChanges({
  sentence,
  dirty,
  saveable,
  save,
  discard,
  above,
}: Changes & {
  /** Shown over any other dialog or sheet open, as it is when the page itself asks. */
  above?: boolean;
}) {
  useKeepUnsaved(dirty);
  // Where the editor was going when it asked, while it asks.
  const [going, setGoing] = useState<(() => void) | null>(null);
  const leave: Leave = (then) => (dirty ? setGoing(() => then) : then());
  const goOn = () => {
    setGoing(null);
    going?.();
  };
  const asking = going && (
    <SaveChangesDialog
      saveable={saveable}
      discard={() => {
        discard?.();
        goOn();
      }}
      save={async () => {
        const saved = await save();
        if (saved) goOn();
        return saved;
      }}
      stay={() => setGoing(null)}
      above={above}
    >
      {sentence}
    </SaveChangesDialog>
  );
  return { leave, asking };
}
