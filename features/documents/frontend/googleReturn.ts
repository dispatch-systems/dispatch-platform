import { useEffect, useRef, useState } from 'react';
import { hashQuery } from '../../../core/shell/frontend/runtime/navigation.js';
import { useAction } from '../../../core/shell/frontend/runtime/useAction.js';

// What Google sent the browser back with, after a sign-in started on Settings' Connections or
// on Documents. Its state says which sign-in it was: connecting the DSP's account, or linking
// a member's own.

type GoogleReturn = { state: string; code: string; error: string };
/** What Google sent back, until the card or page it's for starts finishing it. */
let pending: GoogleReturn | undefined;
const FIELDS = ['googleState', 'googleCode', 'googleError'];

/**
 * What Google sent the browser back with, taken out of the address so the code is neither used
 * twice nor left in the browser's history; the rest of the address stays. It is kept until the
 * card or page it's for starts finishing it: React may set aside a first render and render it
 * again, and that render finds the address already clean.
 */
function takeGoogleReturn() {
  const query = hashQuery();
  const state = query.get('googleState');
  if (state) {
    pending = { state, code: query.get('googleCode') ?? '', error: query.get('googleError') ?? '' };
    for (const field of FIELDS) query.delete(field);
    const [page] = location.hash.split('?');
    const rest = query.toString();
    history.replaceState(
      history.state,
      '',
      `${location.pathname}${location.search}${page}${rest ? `?${rest}` : ''}`,
    );
  }
  return pending;
}
/** Lets `returned` go, as the card or page it's for finishes it: a later visit doesn't find it. */
function settle(returned: GoogleReturn) {
  if (returned === pending) pending = undefined;
}
/** Whether a sign-in linked a member's own Google account, rather than connecting the DSP's. */
export const isLink = (returned: GoogleReturn) => returned.state.includes('.link.');
/** Why Google sent the browser back without a code. */
const cancelled = (error: string) =>
  error === 'access_denied'
    ? 'Google sign-in was cancelled, so nothing changed.'
    : "Google didn't finish signing in. Try again.";

/**
 * Finishes the sign-in Google sent the browser back from, when it's `mine`, the kind the
 * card or page is for: once, as soon as what calls it is drawn. Whether it's finishing, and why
 * it didn't finish.
 */
export function useGoogleReturn(
  mine: (returned: GoogleReturn) => boolean,
  finish: (state: string, code: string) => Promise<void>,
  success: string,
) {
  const [returned] = useState(() => {
    const found = takeGoogleReturn();
    return found && mine(found) ? found : undefined;
  });
  const finishing = useAction(finish, { success, inline: true });
  const started = useRef(false);
  useEffect(() => {
    if (!returned) return;
    settle(returned);
    if (!returned.code || started.current) return;
    started.current = true;
    void finishing.run(returned.state, returned.code);
  }, [returned, finishing]);
  return {
    busy: finishing.busy,
    notice: (returned?.error && cancelled(returned.error)) || finishing.error,
  };
}
