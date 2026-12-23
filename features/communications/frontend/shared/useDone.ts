import type { Conversation, Group } from '../../api/index.js';
import { useAction } from '../../../../core/shell/frontend/runtime/useAction.js';

/**
 * Marking a conversation, or a group, Done: `show` has the list show it done at once, and as the
 * server had it once `save` has saved it. One that fails has the page read the list afresh, as the
 * server has it, in turn with every update.
 */
export function useDone<T extends Conversation | Group>({
  show,
  save,
  readAfresh,
}: {
  show: (listed: T) => void;
  save: (listed: T) => Promise<T>;
  readAfresh: () => void;
}) {
  const marking = useAction(async (listed: T) => show(await save(listed)));
  return (listed: T) => {
    show({ ...listed, state: 'done', waitingSince: null });
    void marking.run(listed).then((saved) => {
      if (!saved) readAfresh();
    });
  };
}
