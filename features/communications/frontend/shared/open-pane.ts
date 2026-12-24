import type { CommunicationsWorkspace } from '../../api/index.js';
import type { Drafts } from '../conversations/drafts.js';

/** What the page gives whichever pane is open, a conversation's or a group's. */
export type OpenPane = {
  /** The DSP's workspaces, as each update brings them. */
  workspaces: readonly CommunicationsWorkspace[];
  /** Whether it's as narrow as on a phone, alone or beside the list, and drawn as there. */
  narrow: boolean;
  /** Whether what opens beside it, a profile or a group's people, is a column of its own. */
  docked: boolean;
  /** What's written in each conversation and to each group, kept by the page. */
  drafts: Drafts;
  timeZone: string;
  now: number;
  /** Has the page read the list afresh, as after a write that failed. */
  readAfresh: () => void;
  /** Leaves it for the list, as its Back does, and as it's no longer there. */
  back: () => void;
  /** Next waiting: opens the one waiting longest of the section shown, while another waits. */
  next?: () => void;
};
