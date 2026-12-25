import { useCallback, useEffect, useState, useSyncExternalStore } from 'react';
import type { Communications, Conversation, Group } from '../../api/index.js';
import { longPoll } from '../../../../core/shell/frontend/runtime/long-poll.js';
import { messageOf } from '../../../../core/shell/frontend/lib/errors.js';
import { useLine } from '../line.js';
import type { LineReads } from './line-reads.js';
import { sectionNamed, type Section } from './sections.js';
import {
  lastAnswered,
  readsNext,
  shownWorkspace,
  withConversation,
  withGroup,
  withOlder,
} from './inbox.js';

/** The version of who is writing the page says it has as it opens, which is none's: what changed
 * is then answered at once, with the phones and the workspaces as they are now. */
const NO_TYPING = -1;

/**
 * The DSP's conversations and groups of the page's line as they are now: every one waiting, and those answered of
 * every workspace or the one `chosen` (`team`, while it's one of two or more Communications works
 * in, and the list as read shows `ofWorkspace`, a section of workspaces); at once as `reads` kept
 * them, else read, then kept up to date by waiting on each change (`updates`), and read afresh when the
 * server says to, the page comes back into view, the browser comes back online or another
 * workspace is chosen. `changed` says which conversations and groups the latest update changed,
 * for the one open to read again; `caughtUp`, whether the list is as the server answered since the
 * page opened, not only as `reads` kept it.
 */
export function useInbox(
  reads: LineReads,
  chosen: string | undefined,
  ofWorkspace: (inbox: Communications) => boolean,
) {
  const { texting } = useLine();
  const inbox = useSyncExternalStore(reads.watch, () => reads.inbox);
  const changed = useSyncExternalStore(reads.watch, () => reads.changed);
  const caughtUp = useSyncExternalStore(reads.watch, () => reads.caughtUp);
  const team = inbox && ofWorkspace(inbox) ? shownWorkspace(chosen, inbox.workspaces) : undefined;
  const [error, setError] = useState('');
  const [generation, setGeneration] = useState(0);
  /** Reads the list afresh, as when Slack was connected or updated. */
  const refresh = useCallback(() => {
    reads.expire();
    setGeneration((n) => n + 1);
  }, [reads]);

  useEffect(() => {
    reads.open();
    return () => reads.leave();
  }, [reads]);
  useEffect(() => {
    if (reads.team !== team) reads.expire();
    const poll = longPoll(
      async (signal) => {
        const listed = reads.inbox;
        if (reads.stale || !listed) {
          const read = await texting.getOverview(signal, team);
          if (signal.aborted) return;
          reads.read(read, team);
        } else {
          const update = await texting.getUpdates(
            listed.revision,
            reads.caughtUp ? listed.typing.version : NO_TYPING,
            AbortSignal.any([signal, AbortSignal.timeout(30_000)]),
          );
          if (signal.aborted) return;
          reads.update(listed, update);
        }
        setError('');
      },
      (cause) => {
        setError(messageOf(cause));
        reads.expire();
      },
    );
    const resume = () => {
      poll.pause();
      reads.expire();
      void poll.listen();
    };
    document.addEventListener('visibilitychange', resume);
    window.addEventListener('online', resume);
    void poll.listen();
    return () => {
      poll.dispose();
      document.removeEventListener('visibilitychange', resume);
      window.removeEventListener('online', resume);
    };
  }, [texting, reads, generation, team]);

  /** Shows a conversation as one of the page's own writes left it. */
  const show = useCallback(
    (conversation: Conversation) => {
      if (reads.inbox) reads.show(withConversation(reads.inbox, conversation));
    },
    [reads],
  );
  /** Shows a group as one of the page's own writes left it. */
  const showGroup = useCallback(
    (group: Group) => {
      if (reads.inbox) reads.show(withGroup(reads.inbox, group));
    },
    [reads],
  );
  const [reading, setReading] = useState(false);
  // Whether the latest read of older ones failed: then read again only as asked again.
  const [olderFailed, setOlderFailed] = useState(false);
  /** Reads the answered conversations and groups older than the last listed of the section that
   * `shown`'s list reads next: its own, or in Recents the one it stops at. */
  const readOlder = useCallback(
    async (shown: Section) => {
      const listed = reads.inbox;
      const section = listed && readsNext(listed, shown);
      const last = section && lastAnswered(listed, section);
      if (!listed || !section || !last || reading) return;
      setReading(true);
      setOlderFailed(false);
      try {
        const asked = reads.team;
        const older = await texting.olderConversations(last, sectionNamed(section).listing(asked));
        // Read while another workspace's list came, it isn't of that list.
        if (reads.inbox && reads.team === asked) reads.show(withOlder(reads.inbox, older, section));
      } catch (cause) {
        setError(messageOf(cause));
        setOlderFailed(true);
      } finally {
        setReading(false);
      }
    },
    [texting, reads, reading],
  );
  return {
    inbox,
    caughtUp,
    team,
    changed,
    error,
    refresh,
    show,
    showGroup,
    readOlder,
    olderFailed,
  };
}
