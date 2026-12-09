import { useEffect, useRef, useState } from 'react';
import { SaveChangesDialog } from '../../../core/shell/frontend/ui/index.js';
import { useLeaveGuard, type Leave } from '../../../core/shell/frontend/runtime/leave.js';

/**
 * An editor's unsaved changes, kept until someone saves or discards them, as the editor is left
 * through `leave` or the page it's on moves on (Settings asks its sections' editors through
 * `useLeaveGuard`). With none (`dirty` false), either goes on at once; with some, `asking`,
 * drawn while it asks, is core's `SaveChangesDialog`, and Save goes on once `save` has saved.
 * Unlike core's `useUnsavedEdits`, nothing is left while `busy`, once discarded every leave goes
 * on, and closing the browser tab drops them silently.
 */
export function useSaveChanges({
  what,
  dirty,
  saveable,
  save,
  busy = false,
}: {
  /** What has the changes, as the question names it: "This category". */
  what: string;
  dirty: boolean;
  busy?: boolean;
  saveable: boolean;
  /** Saves the changes; whether leaving should go on. */
  save: () => Promise<boolean>;
}) {
  const [then, setThen] = useState<(() => void) | null>(null);
  const released = useRef(false);
  const leave: Leave = (next) => {
    if (busy) return;
    if (released.current || !dirty) next();
    else setThen(() => next);
  };
  const guard = useRef<Leave | null>(null);
  useEffect(() => {
    guard.current = leave;
  });
  useLeaveGuard(guard);
  const asking = then && (
    <SaveChangesDialog
      saveable={saveable}
      discard={() => {
        released.current = true;
        setThen(null);
        then();
      }}
      save={async () => {
        const goOn = await save();
        if (goOn) {
          setThen(null);
          then();
        }
        return goOn;
      }}
      stay={() => setThen(null)}
      above
    >
      {what} has unsaved changes.
    </SaveChangesDialog>
  );
  return { leave, asking };
}
