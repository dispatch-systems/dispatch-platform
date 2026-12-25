import { begins, path } from '../../../core/shell/frontend/runtime/data-policy.js';
import type { CacheRules } from '../../../core/shell/frontend/runtime/slots.js';

// What a line's writes change of its cached reads: Dispatch Phone's own and another feature's
// alike. Loaded up front with each's manifest.

// A message sent or sent again, and a conversation or group marked done. A photo added to a
// message isn't here: an upload reads nothing again, whatever the rule says.
const answering = /\/(?:conversations|groups)\/[^/]+\/(?:messages(?:\/[^/]+\/retry)?|done)$/;

/** Whether a write changes a read, of a line whose addresses are those `here`: each of its writes
 * changes its reads, but saying who is typing, which changes none, and answering, which changes
 * how many wait alone: the page's wait brings it all else. Driver Match's writes change whom those
 * waiting are with, as they're named. */
export const lineWrites =
  (here: (path: string) => boolean): NonNullable<CacheRules['write']> =>
  (write, url) => {
    const waiting = here(url) && path(url).endsWith('/waiting');
    if (begins(write, '/api/dsp/driver-match')) return waiting;
    if (!here(write)) return undefined;
    if (write.endsWith('/typing')) return false;
    return answering.test(write) ? waiting : here(url);
  };
