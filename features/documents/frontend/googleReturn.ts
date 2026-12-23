import {
  useSignInReturn,
  type SignInReturn,
} from '../../../core/shell/frontend/runtime/sign-in-return.js';
import { useAction } from '../../../core/shell/frontend/runtime/useAction.js';

// What Google sent the browser back with, after a sign-in started on Settings' Connections or
// on Documents. Its state says which sign-in it was: connecting the DSP's account, or linking
// a member's own.

/** Whether a sign-in linked a member's own Google account, rather than connecting the DSP's. */
export const isLink = (returned: SignInReturn) => returned.state.includes('.link.');
/** Why Google sent the browser back without a code. */
const cancelled = (error: string) =>
  error === 'access_denied'
    ? 'Google sign-in was cancelled, so nothing changed.'
    : "Google didn't finish signing in. Try again.";

/**
 * Finishes the sign-in Google sent the browser back from with `finish`, when it's `mine`, the
 * kind the card or page is for. Whether it's finishing, and why it didn't finish.
 */
export function useGoogleReturn(
  mine: (returned: SignInReturn) => boolean,
  finish: (state: string, code: string) => Promise<void>,
  success: string,
) {
  const finishing = useAction(finish, { success, inline: true });
  const returned = useSignInReturn(
    'google',
    ({ state, code }) => {
      if (code) void finishing.run(state, code);
    },
    mine,
  );
  return {
    busy: finishing.busy,
    notice: (returned?.error && cancelled(returned.error)) || finishing.error,
  };
}
