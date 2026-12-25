import { useEffect, useRef } from 'react';
import { useLeaveGuard, type Leave } from './leave.js';
import { useSaveChanges, type Changes } from './useSaveChanges.js';

/**
 * The unsaved edits of an editor on a page that asks its editors before it moves on: asked about
 * as `useSaveChanges` does, over any dialog open, as the editor is left through `leave` or the
 * page moves on.
 */
export function useUnsavedEdits({
  busy = false,
  asksOnce = false,
  ...edits
}: Changes & {
  /** Whether the editor is saving: nothing leaves it meanwhile. */
  busy?: boolean;
  /**
   * Whether every later leave goes on once one was let, for an editor whose own way out moves the
   * page, which asks it again.
   */
  asksOnce?: boolean;
}) {
  const { leave: ask, asking } = useSaveChanges({ ...edits, above: true });
  const answered = useRef(false);
  const leave: Leave = (then) => {
    if (busy) return;
    if (!edits.dirty) return then();
    if (asksOnce && answered.current) {
      // Written on after the answer, as where signing out then failed, they go as they did then.
      edits.discard?.();
      return then();
    }
    ask(() => {
      answered.current = true;
      then();
    });
  };
  const guard = useRef<Leave | null>(null);
  useEffect(() => {
    guard.current = leave;
  });
  useLeaveGuard(guard);
  return { leave, asking };
}

/** Has the browser ask before the tab closes or reloads while there are unsaved edits. */
export function useTabAsks(dirty: boolean) {
  useEffect(() => {
    if (!dirty) return;
    const stay = (event: BeforeUnloadEvent) => event.preventDefault();
    window.addEventListener('beforeunload', stay);
    return () => window.removeEventListener('beforeunload', stay);
  }, [dirty]);
}
