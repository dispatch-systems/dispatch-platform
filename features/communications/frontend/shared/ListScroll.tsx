import { Component, createRef, type MouseEvent, type ReactNode } from 'react';

// The list's rows, scrolling on their own. As someone else's change moves them, as a text that
// puts its conversation on top does, a press aimed at one row would land on the one that took its
// place, and Done can't be taken back: a click or a tap on a row that just moved does nothing.

/** How long after a row moves a press on it does nothing: too soon to have been aimed at it. */
const SETTLES_MS = 400;

type Place = { top: number; bottom: number };

/**
 * Notes, by the places on the screen just before and just after the change, which rows moved.
 * Before is as React is about to change the page, which only a class component is told.
 */
export class ListScroll extends Component<{
  /** What the list shows, as chosen or searched: another choice moves its rows by one's own doing. */
  shows: string;
  /** What others' changes came in, each another object once it brings one; one's own Done moves no
   * row by them. One still undefined is being read for the first time, as the list opens. */
  news: readonly unknown[];
  children: ReactNode;
}> {
  private readonly scroll = createRef<HTMLDivElement>();
  /** When each row that moved lately did, by its ID. */
  private moved = new Map<string, number>();

  override getSnapshotBeforeUpdate(before: ListScroll['props']) {
    const { shows, news } = this.props;
    const brought = before.news.some((each, at) => each !== undefined && each !== news[at]);
    return brought && before.shows === shows ? this.places() : null;
  }

  override componentDidUpdate(
    _props: ListScroll['props'],
    _state: unknown,
    before: Map<string, Place> | null,
  ) {
    if (!before) return;
    const now = performance.now();
    this.moved = new Map([...this.moved].filter(([, at]) => now - at < SETTLES_MS));
    for (const [id, { top, bottom }] of this.places()) {
      const was = before.get(id);
      const jumped = was
        ? Math.abs(was.top - top) >= 1
        : [...before.values()].some((other) => other.top < bottom && top < other.bottom);
      if (jumped) this.moved.set(id, now);
    }
  }

  /** Each row's place on the screen, by its ID. */
  private places() {
    const rows = this.scroll.current?.querySelectorAll<HTMLElement>('[data-row]') ?? [];
    return new Map<string, Place>(
      [...rows].map((row) => [row.dataset['row']!, row.getBoundingClientRect()]),
    );
  }

  /** Stops a press on a row that just moved before the row hears it; the keyboard's, whose focus
   * moves with its row, goes on (`detail` 0). */
  private readonly press = (event: MouseEvent) => {
    const row = (event.target as Element).closest<HTMLElement>('[data-row]');
    const at = row && this.moved.get(row.dataset['row']!);
    if (event.detail > 0 && at != null && performance.now() - at < SETTLES_MS)
      event.stopPropagation();
  };

  override render() {
    return (
      <div className="list-scroll" ref={this.scroll} onClickCapture={this.press}>
        {this.props.children}
      </div>
    );
  }
}
