import { useState } from 'react';
import type { Group } from '../../api/index.js';
import type { Draft } from '../slack/groups/GroupDraft.js';
import type { Pick } from '../slack/groups/groups.js';

/** Whom a message to a group is to, kept as another opens, and what the list's row says of it;
 * and once it's `sent`, neither, the group listed and opened. */
export function useGroupDraft({
  showGroup,
  openGroup,
}: {
  showGroup: (group: Group) => void;
  openGroup: (id: string) => void;
}) {
  const [picks, setPicks] = useState<Pick[]>([]);
  const [draft, setDraft] = useState<Draft>({ name: '', people: 0 });
  const sent = (group: Group) => {
    setPicks([]);
    setDraft({ name: '', people: 0 });
    showGroup(group);
    openGroup(group.id);
  };
  return { picks, setPicks, draft, setDraft, sent };
}
