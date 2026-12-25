import type {
  Communications,
  CommunicationsUpdates,
  Conversation,
  DispatchPhone,
} from '../../api/index.js';
import { dataCache } from '../../../../core/shell/frontend/runtime/data-cache.js';
import { ConversationReads } from '../conversations/reads.js';
import { keptAt, type TextingLine } from '../line.js';
import { updated, withOlder, type Changed } from './inbox.js';
import { sectionNamed, type Section } from './sections.js';

// What the page read of its line: the list, and the conversations read. Kept while Dispatch is
// open in the tab, outside the page, so it opens at once as it was left while the list is read
// afresh; in memory alone, and gone as the session or the view of the DSP changes.

export class LineReads {
  /** The list the page's own writes and each update change in turn. */
  inbox?: Communications;
  /** Counted on across openings, as the conversations go by the count (`ConversationReads`). */
  changed: Changed = { at: 0, ids: 'all' };
  /** The latest reading of the list, with the workspace whose answered conversations it holds,
   * none for every one's: none until the page has read it since it opened. */
  private reading?: { team?: string };
  readonly conversations: ConversationReads;
  private readonly watchers = new Set<() => void>();
  constructor(
    private readonly texting: TextingLine['texting'],
    timeZone: string,
  ) {
    this.conversations = new ConversationReads(texting, timeZone);
  }

  /** Whether the list was read since the page opened, so it's no longer only as the page was
   * left. */
  get caughtUp() {
    return this.reading !== undefined;
  }
  /** Calls `watch` as the list or `changed` does, until what this answers is called. */
  readonly watch = (watch: () => void) => {
    this.watchers.add(watch);
    return () => {
      this.watchers.delete(watch);
    };
  };
  /** The page is left: its reads stop, and what they brought is kept. */
  leave() {
    this.reading = undefined;
    this.conversations.leave();
  }
  /** The list read afresh, `read`, with the answered conversations of `team`. */
  read(read: Communications, team?: string) {
    const before = this.inbox?.revision;
    const first = !this.caughtUp;
    this.reading = { team };
    this.show(read, first);
    // With nothing changed since, as when another workspace is chosen, the conversation open
    // needs no reading again.
    if (read.revision !== before) this.tell('all');
  }
  /** What changed since the list `listed`, `update`. */
  update(listed: Communications, update: CommunicationsUpdates) {
    this.show(updated(this.inbox ?? listed, update));
    const ids = [...update.conversations, ...update.groups].map((each) => each.id);
    if (ids.length) this.tell(ids);
  }
  /** Reads the answered ones of `section` older than `last`, its last listed, into the list:
   * unless it was read afresh meanwhile, or the page left, as they'd be of the list before. */
  async readOlder(section: Section, last: Pick<Conversation, 'id' | 'lastAt'>) {
    const { reading } = this;
    const older = await this.texting.olderConversations(
      last,
      sectionNamed(section).listing(reading?.team),
    );
    if (this.inbox && this.reading === reading) this.show(withOlder(this.inbox, older, section));
  }
  /** Shows the list as `next`. The sidebar's count, and every page's banner of the phones down,
   * are read again as the page `first` reads how many wait and how the phones stand, and once
   * either changes. */
  show(next: Communications, first = false) {
    if (
      first ||
      this.inbox?.waiting !== next.waiting ||
      standing(this.inbox?.phones) !== standing(next.phones)
    )
      dataCache.invalidate((key) => key === this.texting.waitingUrl);
    this.inbox = next;
    this.notify();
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
