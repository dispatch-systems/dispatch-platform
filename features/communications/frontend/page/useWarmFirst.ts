import { useEffect } from 'react';
import { cacheLimits } from '../../../../core/shell/frontend/runtime/data-cache.js';
import type { ConversationReads } from '../conversations/reads.js';
import type { Row } from '../inbox/inbox.js';
import type { Changed } from '../inbox/line-reads.js';

/** How many of the first waiting are read before they're opened. */
const WARMED = 3;

/** The first few waiting of those `shown`, the likeliest opened next, read once the page has read
 * what it opened, and again once an update changes them. */
export function useWarmFirst(reads: ConversationReads, shown: readonly Row[], changed: Changed) {
  const waitingFirst = shown
    .filter((each) => each.kind === 'conversation' && each.row.state === 'waiting')
    .slice(0, WARMED)
    .map((each) => each.row.id)
    .join(' ');
  useEffect(() => {
    if (!waitingFirst) return;
    const later = setTimeout(() => {
      for (const id of waitingFirst.split(' ')) reads.warm(id);
    }, cacheLimits.preloadDelayMs);
    return () => clearTimeout(later);
  }, [reads, waitingFirst, changed]);
}
