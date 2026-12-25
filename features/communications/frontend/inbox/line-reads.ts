import type { Communications, CommunicationsUpdates, DispatchPhone } from '../../api/index.js';
import { dataCache } from '../../../../core/shell/frontend/runtime/data-cache.js';
import { ConversationReads } from '../conversations/reads.js';
import { keptAt, type TextingLine } from '../line.js';
import { updated, type Changed } from './inbox.js';

// What the page read of its line: the list as it is now, and the conversations read. Kept while
// Dispatch is open in the tab, outside the page, so it opens as it was left and asks only what
// changed since, or for the list afresh once a write on another page may have changed whom it
// names; in memory alone, and gone as the session or the view of the DSP changes.

export class LineReads {
  /** The list the page's own writes and each update change in turn. */
  inbox?: Communications;
  /** The workspace whose answered conversations the list holds, none for every one's, which
   * reading older ones goes on in. */
  team?: string;
  /** Counted on across openings, as the conversations go by the count (`ConversationReads`). */
  changed: Changed = { at: 0, ids: 'all' };
  /** Whether the list is read afresh next, not only what changed since. */
  stale = true;
  /** Whether the server has answered since the page opened, so the list is no longer only as the
   * page was left. */
  caughtUp = false;
  /** The sidebar's count as the page was left: a write since that changes it, as a name edited in
   * Driver Match does, may change the list too. */
  private left?: number;
  readonly conversations: ConversationReads;
  private readonly watchers = new Set<() => void>();
  constructor(
    private readonly texting: TextingLine['texting'],
    timeZone: string,
  ) {
    this.conversations = new ConversationReads(texting, timeZone);
  }

  /** Calls `watch` as the list or `changed` does, until what this answers is called. */
  readonly watch = (watch: () => void) => {
    this.watchers.add(watch);
    return () => {
      this.watchers.delete(watch);
    };
  };
  /** The page opens. */
  open() {
    if (this.left !== this.waiting()) this.expire();
  }
  /** The page is left: its reads stop, and what they brought is kept. */
  leave() {
    this.caughtUp = false;
    this.left = this.waiting();
    this.conversations.leave();
  }
  /** Has the list read afresh next. */
  expire() {
    this.stale = true;
  }
  /** The list read afresh, `read`, with the answered conversations of `team`. */
  read(read: Communications, team?: string) {
    const before = this.inbox?.revision;
    this.stale = false;
    this.team = team;
    this.answered(read);
    // With nothing changed since, as when another workspace is chosen, the conversation open
    // needs no reading again.
    if (read.revision !== before) this.tell('all');
  }
  /** What changed since the list `listed`, `update`, or that it's to be read afresh. */
  update(listed: Communications, update: CommunicationsUpdates) {
    if (update.reset) return this.expire();
    this.answered(updated(this.inbox ?? listed, update));
    const ids = [...update.conversations, ...update.groups].map((each) => each.id);
    if (ids.length) this.tell(ids);
  }
  /** Shows the list as `next`. */
  show(next: Communications) {
    if (
      this.inbox?.waiting !== next.waiting ||
      standing(this.inbox?.phones) !== standing(next.phones)
    )
      this.countAgain();
    this.inbox = next;
    this.notify();
  }
  /** Shows the list as the server answered it, `next`. */
  private answered(next: Communications) {
    if (!this.caughtUp) this.countAgain();
    this.caughtUp = true;
    this.show(next);
  }
  /** Has the sidebar's count, and every page's banner of the phones down, read again: as the page
   * first hears how many wait and how the phones stand, as they may have read otherwise since it
   * was left, and once either changes. */
  private countAgain() {
    dataCache.invalidate((key) => key === this.texting.waitingUrl);
  }
  /** Which reading of the sidebar's count is the latest: another once a write changes it. */
  private waiting() {
    return dataCache.peek(this.texting.waitingUrl).generation;
  }
  /** Tells the conversations, before the page draws, so one opened as the page reads afresh is
   * read once. */
  private tell(ids: Changed['ids']) {
    this.changed = { at: this.changed.at + 1, ids };
    this.conversations.change(this.changed);
    this.notify();
  }
  private notify() {
    for (const watch of this.watchers) watch();
  }
}

/** How the DSP's phones stand, as every page's banner reads it: each online, or able to send. */
const standing = (phones: readonly DispatchPhone[] | undefined) =>
  phones?.map((phone) => `${phone.id}:${phone.online}:${phone.cantSend}`).join() ?? '';

const kept = new Map<string, LineReads>();
dataCache.onClear(() => kept.clear());
/** What `user` read of `line` at the DSP `dsp`, one store however often the page opens. */
export function lineReadsOf(line: TextingLine, dsp: string, user: string, timeZone: string) {
  const id = `${keptAt(line, dsp)}:${user}:${timeZone}`;
  let reads = kept.get(id);
  if (!reads) {
    reads = new LineReads(line.texting, timeZone);
    kept.set(id, reads);
  }
  return reads;
}
