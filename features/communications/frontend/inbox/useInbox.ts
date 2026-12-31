import { connected, connectivity } from '../../../../core/shell/frontend/runtime/connectivity.js';
import { useCallback, useEffect, useState, useSyncExternalStore } from 'react';
import type { Communications, Conversation, Group } from '../../api/index.js';
import { longPoll } from '../../../../core/shell/frontend/runtime/long-poll.js';
import { messageOf } from '../../../../core/shell/frontend/lib/errors.js';
import { useLine } from '../line.js';
import type { LineReads } from './line-reads.js';
import type { Section } from './sections.js';
import { lastAnswered, readsNext, shownWorkspace, withConversation, withGroup } from './inbox.js';

/**
 * The DSP's conversations and groups of the page's line as they are now: every one waiting, and
 * those answered of every workspace or the one `chosen` (`team`, while it's one of two or more
 * Communications works in, and the list as read shows `ofWorkspace`, a section of workspaces); as
 * `reads` kept them until they're read, then kept up to date by waiting on each change (`updates`),
 * and read afresh when the server says to, the page comes back into view, the browser comes back
 * online or another workspace is chosen. `changed` says which conversations and groups the latest
 * update changed, for the one open to read again; `caughtUp`, whether the list was read since the
 * page opened.
 */
export function useInbox(
  reads: LineReads,
  chosen: string | undefined,
  ofWorkspace: (inbox: Communications, caughtUp: boolean) => boolean,
) {
  const { texting } = useLine();
  const inbox = useSyncExternalStore(reads.watch, () => reads.inbox);
  const changed = useSyncExternalStore(reads.watch, () => reads.changed);
  const caughtUp = useSyncExternalStore(reads.watch, () => reads.caughtUp);
  const team =
    inbox && ofWorkspace(inbox, caughtUp) ? shownWorkspace(chosen, inbox.workspaces) : undefined;
  const [error, setError] = useState('');
  const [generation, setGeneration] = useState(0);
  /** Reads the list afresh, as when Slack was connected or updated. */
  const refresh = useCallback(() => setGeneration((n) => n + 1), []);

  useEffect(() => () => reads.leave(), [reads]);
  useEffect(() => {
    let fresh = true;
    const poll = longPoll(
      async (signal) => {
        const listed = reads.inbox;
        if (fresh || !listed) {
          const read = await texting.getOverview(signal, team);
          if (signal.aborted) return;
          fresh = false;
          reads.read(read, team);
        } else {
          const update = await texting.getUpdates(
            listed.revision,
            listed.typing.version,
            AbortSignal.any([signal, AbortSignal.timeout(30_000)]),
          );
          if (signal.aborted) return;
          if (update.reset) fresh = true;
          else reads.update(listed, update);
        }
        setError('');
      },
      (cause) => {
        setError(messageOf(cause));
        fresh = true;
      },
    );
    const resume = () => {
      poll.pause();
      fresh = true;
      if (!document.hidden && connected()) void poll.listen();
    };
    document.addEventListener('visibilitychange', resume);
    connectivity.addEventListener('online', resume);
    resume();
    return () => {
      poll.dispose();
      document.removeEventListener('visibilitychange', resume);
      connectivity.removeEventListener('online', resume);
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
      // None of a list only kept, which is read afresh first.
      if (!section || !last || !reads.caughtUp || reading) return;
      setReading(true);
      setOlderFailed(false);
      try {
        await reads.readOlder(section, last);
      } catch (cause) {
        setError(messageOf(cause));
        setOlderFailed(true);
      } finally {
        setReading(false);
      }
    },
    [reads, reading],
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
