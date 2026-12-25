import { useEffect } from 'react';
import type { Conversation, Group } from '../../api/index.js';
import type { Row } from '../inbox/inbox.js';
import type { Layout } from './useLayout.js';

/**
 * Side by side, something is always open: `first`, the first listed with a conversation, until
 * another is chosen, and as the page widens to show both; but nothing while the page is `busy`
 * with something open, with the board, or catching up with what changed since it was left.
 */
export function useFirstOpened({
  first,
  busy,
  layout,
  select,
  openGroup,
}: {
  first?: Row;
  busy: boolean;
  layout?: Layout;
  select: (id: string) => void;
  openGroup: (id: string) => void;
}) {
  const kind = first?.kind;
  const row: Conversation | Group | undefined = first?.row;
  useEffect(() => {
    if (busy || !row || !layout || layout === 'phone') return;
    if (kind === 'group') openGroup(row.id);
    else select(row.id);
  }, [busy, kind, row, layout, select, openGroup]);
}
