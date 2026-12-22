import { useCallback, useEffect, useRef, useState } from 'react';
import type { Communications, Conversation, DispatchPhone, Group } from '../../api/index.js';
import { longPoll } from '../../../../core/shell/frontend/runtime/long-poll.js';
import { dataCache } from '../../../../core/shell/frontend/runtime/data-cache.js';
import { messageOf } from '../../../../core/shell/frontend/lib/errors.js';
import { useLine } from '../line.js';
import { sectionNamed, type Section } from './sections.js';
import {
  lastAnswered,
  readsNext,
  shownWorkspace,
  updated,
  withConversation,
  withGroup,
  withOlder,
} from './inbox.js';

/** What changed in the latest update: the conversations and groups, or every one after reading
 * afresh. */
export type Changed = { at: number; ids: readonly string[] | 'all' };

/**
 * The DSP's conversations and groups of the page's line as they are now: every one waiting, and those answered of
 * every workspace or the one `chosen` (`team`, while it's one of two or more Communications works
 * in, and the list as read shows `ofWorkspace`, a section of workspaces); read, then kept up to date by waiting on each change (`updates`), and read afresh when the
 * server says to, the page comes back into view, the browser comes back online or another
 * workspace is chosen. `changed` says which conversations and groups the latest update changed,
 * for the one open to read again.
 */
export function useInbox(
  chosen: string | undefined,
  ofWorkspace: (inbox: Communications) => boolean,
) {
  const { texting } = useLine();
  const [inbox, setInbox] = useState<Communications>();
  const team = inbox && ofWorkspace(inbox) ? shownWorkspace(chosen, inbox.workspaces) : undefined;
  const [changed, setChanged] = useState<Changed>({ at: 0, ids: 'all' });
  const [error, setError] = useState('');
  const [generation, setGeneration] = useState(0);
  // The list the page's own writes and each update change in turn, and the workspace whose
  // answered conversations it holds, which reading older ones goes on in.
  const current = useRef<Communications | undefined>(undefined);
  const scope = useRef<string | undefined>(undefined);
  const change = useCallback(
    (next: Communications) => {
      // The sidebar's count, and every page's banner of the phones down, read again as the page
      // first reads how many wait and how the phones stand, and once either changes.
      if (
        current.current?.waiting !== next.waiting ||
        standing(current.current?.phones) !== standing(next.phones)
      )
        dataCache.invalidate((key) => key === texting.waitingUrl);
      current.current = next;
      setInbox(next);
    },
    [texting],
  );
  /** Reads the list afresh, as when Slack was connected or updated. */
  const refresh = useCallback(() => setGeneration((n) => n + 1), []);

  useEffect(() => {
    let fresh = true;
    const poll = longPoll(
      async (signal) => {
        const listed = current.current;
        if (fresh || !listed) {
          const read = await texting.getOverview(signal, team);
          if (signal.aborted) return;
          fresh = false;
          scope.current = team;
          change(read);
          // Read afresh with nothing changed since, as when another workspace is chosen, the
          // conversation open needs no reading again.
          if (read.revision !== listed?.revision)
            setChanged((last) => ({ at: last.at + 1, ids: 'all' }));
        } else {
          const update = await texting.getUpdates(
            listed.revision,
            listed.typing.version,
            AbortSignal.any([signal, AbortSignal.timeout(30_000)]),
          );
          if (signal.aborted) return;
          if (update.reset) fresh = true;
          else {
            change(updated(current.current ?? listed, update));
            const ids = [...update.conversations, ...update.groups].map((each) => each.id);
            if (ids.length) setChanged((last) => ({ at: last.at + 1, ids }));
          }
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
      if (!document.hidden && navigator.onLine) void poll.listen();
    };
    document.addEventListener('visibilitychange', resume);
    window.addEventListener('online', resume);
    resume();
    return () => {
      poll.dispose();
      document.removeEventListener('visibilitychange', resume);
      window.removeEventListener('online', resume);
    };
  }, [texting, change, generation, team]);

  /** Shows a conversation as one of the page's own writes left it. */
  const show = useCallback(
    (conversation: Conversation) => {
      if (current.current) change(withConversation(current.current, conversation));
    },
    [change],
  );
  /** Shows a group as one of the page's own writes left it. */
  const showGroup = useCallback(
    (group: Group) => {
      if (current.current) change(withGroup(current.current, group));
    },
    [change],
  );
  const [reading, setReading] = useState(false);
  // Whether the latest read of older ones failed: then read again only as asked again.
  const [olderFailed, setOlderFailed] = useState(false);
  /** Reads the answered conversations and groups older than the last listed of the section that
   * `shown`'s list reads next: its own, or in Recents the one it stops at. */
  const readOlder = useCallback(
    async (shown: Section) => {
      const listed = current.current;
      const section = listed && readsNext(listed, shown);
      const last = section && lastAnswered(listed, section);
      if (!listed || !section || !last || reading) return;
      setReading(true);
      setOlderFailed(false);
      try {
        const asked = scope.current;
        const older = await texting.olderConversations(last, sectionNamed(section).listing(asked));
        // Read while another workspace's list came, it isn't of that list.
        if (current.current && scope.current === asked)
          change(withOlder(current.current, older, section));
      } catch (cause) {
        setError(messageOf(cause));
        setOlderFailed(true);
      } finally {
        setReading(false);
      }
    },
    [texting, change, reading],
  );
  return { inbox, team, changed, error, refresh, show, showGroup, readOlder, olderFailed };
}

/** How the DSP's phones stand, as every page's banner reads it: each online, or able to send. */
const standing = (phones: readonly DispatchPhone[] | undefined) =>
  phones?.map((phone) => `${phone.id}:${phone.online}:${phone.cantSend}`).join() ?? '';
