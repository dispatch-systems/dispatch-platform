import { useEffect, useRef, useState } from 'react';
import { hashQuery, replaceHashQuery } from './navigation.js';

// What another site sent the browser back with, after a sign-in started on a page of Dispatch's:
// in the address's query, as `<site>State` and either `<site>Code` or `<site>Error`.

export type SignInReturn = { state: string; code: string; error: string };
/** What each site sent back, until the page it's for starts finishing it. */
const pending = new Map<string, SignInReturn>();

/**
 * What `site` sent the browser back with, taken out of the address so the code is neither used
 * twice nor left in the browser's history; the rest of the address stays. It is kept until the
 * page it's for starts finishing it: React may set aside a first render and render it again, and
 * that render finds the address already clean.
 */
function take(site: string) {
  const {
    [`${site}State`]: state,
    [`${site}Code`]: code = '',
    [`${site}Error`]: error = '',
    ...rest
  } = Object.fromEntries(hashQuery());
  if (state) {
    pending.set(site, { state, code, error });
    replaceHashQuery(rest);
  }
  return pending.get(site);
}

/**
 * Hands `finish` what `site` sent the browser back with, if it's `mine`, what the caller is for:
 * once, as soon as the caller is drawn. A later visit doesn't find it.
 */
export function useSignInReturn(
  site: string,
  finish: (returned: SignInReturn) => void,
  mine: (returned: SignInReturn) => boolean = () => true,
) {
  const [returned] = useState(() => {
    const found = take(site);
    return found && mine(found) ? found : undefined;
  });
  const started = useRef(false);
  useEffect(() => {
    if (!returned) return;
    if (returned === pending.get(site)) pending.delete(site);
    if (started.current) return;
    started.current = true;
    finish(returned);
  }, [site, returned, finish]);
  return returned;
}
