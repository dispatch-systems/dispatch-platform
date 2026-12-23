import { useFeedback } from '../../../../core/shell/frontend/runtime/feedback.js';
import { useSignInReturn } from '../../../../core/shell/frontend/runtime/sign-in-return.js';
import { useAction } from '../../../../core/shell/frontend/runtime/useAction.js';

// Finishing an install Slack sent the browser back from, started on Settings' Connections, or on
// the page that named itself to `connectSlack`. Why one didn't finish shows at the top of the
// page: a workspace being added has no card yet to show it on.

/** Why Slack sent the browser back without a code. */
const cancelled = (error: string) =>
  error === 'access_denied' ? "Slack wasn't connected." : "Slack didn't finish. Try again.";

/**
 * Finishes the install Slack sent the browser back from with `finish`: once, as soon as what
 * calls it is drawn, as Slack's cards on Connections are. Whether it's finishing.
 */
export function useSlackReturn(finish: (state: string, code: string) => Promise<void>) {
  const { fail } = useFeedback();
  const finishing = useAction(finish, { success: 'Slack connected' });
  useSignInReturn('slack', ({ state, code, error }) => {
    if (code) void finishing.run(state, code);
    else fail(cancelled(error));
  });
  return { busy: finishing.busy };
}
