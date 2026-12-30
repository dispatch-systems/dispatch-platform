import { Fragment, useLayoutEffect, useRef, useState, type ReactNode, type RefObject } from 'react';

type Props<T> = {
  rows: T[];
  keyOf: (row: T) => string;
  estimate: (row: T) => number;
  children: (row: T) => ReactNode;
  selected?: T;
  anchor?: T;
  listRef?: RefObject<HTMLDivElement | null>;
  empty?: ReactNode;
};

// Keep real rows in normal flow. Gaps stand in for rows outside the viewport.
// A focused row and its neighbors stay mounted for native Tab and Shift+Tab.
// Selected stops and the initial route anchor need real nodes for their scroll effects.
export function WindowRows<T>({
  rows,
  keyOf,
  estimate,
  children,
  selected,
  anchor,
  listRef,
  empty,
}: Props<T>) {
  const local = useRef<HTMLDivElement>(null);
  const ref = listRef ?? local;
  const [focused, focus] = useState<string>();
  const [sizes, setSizes] = useState(new Map<string, number>());
  const [viewport, setViewport] = useState({ top: 0, height: 900 });
  const small = rows.length <= 32;
  useLayoutEffect(() => {
    const list = ref.current;
    if (!list || small) return;
    let box: HTMLElement = list;
    const read = () => {
      const top = box.scrollTop - (box === list ? 0 : list.offsetTop);
      const height = box.clientHeight;
      setViewport((prev) =>
        prev.height === height && Math.abs(prev.top - top) < 120 ? prev : { top, height },
      );
    };
    const resize = () => {
      // On short screens the driver summary and search scroll with the list.
      box.removeEventListener('scroll', read);
      box = getComputedStyle(list).overflowY === 'visible' ? list.parentElement! : list;
      box.addEventListener('scroll', read, { passive: true });
      read();
    };
    const observer = new ResizeObserver(resize);
    observer.observe(list);
    observer.observe(list.parentElement!);
    window.addEventListener('resize', resize);
    resize();
    return () => {
      observer.disconnect();
      window.removeEventListener('resize', resize);
      box.removeEventListener('scroll', read);
    };
  }, [ref, small]);

  // The itinerary stays behind the stop. Keep its position unless a map
  // selection or previous/next navigation has taken us outside the viewport.
  useLayoutEffect(() => {
    const list = listRef?.current;
    if (!list || !selected) return;
    const node = list.querySelector<HTMLElement>('[data-active="true"]');
    if (!node) return;
    const box = getComputedStyle(list).overflowY === 'visible' ? list.parentElement! : list;
    const viewport = box.getBoundingClientRect();
    const row = node.getBoundingClientRect();
    if (row.top < viewport.top || row.bottom > viewport.bottom) {
      box.scrollTo({ top: box.scrollTop + row.top - viewport.top - 6, behavior: 'instant' });
    }
  }, [listRef, selected]);
  const mounted = useRef(new Set<string>());
  const estimates = new Map<string, number>();
  const focusIndex = focused ? rows.findIndex((row) => keyOf(row) === focused) : -1;
  const nodes: ReactNode[] = [];
  let offset = 0;
  let gap = 0;
  for (const [index, row] of rows.entries()) {
    const key = keyOf(row);
    const height = sizes.get(key) ?? estimate(row);
    const visible =
      offset + height >= viewport.top - 450 && offset <= viewport.top + viewport.height + 450;
    offset += height;
    if (
      !small &&
      !visible &&
      row !== selected &&
      row !== anchor &&
      index > 1 &&
      index < rows.length - 2 &&
      Math.abs(index - focusIndex) > 1
    ) {
      gap += height;
      continue;
    }
    estimates.set(key, height);
    if (gap) nodes.push(<div key={'gap:' + index} style={{ height: gap }} aria-hidden="true" />);
    gap = 0;
    nodes.push(<Fragment key={'row:' + key}>{children(row)}</Fragment>);
  }

  useLayoutEffect(() => {
    const list = ref.current;
    if (!list || small) return;
    const observer = new ResizeObserver((entries) => {
      setSizes((prev) => {
        let next = prev;
        for (const entry of entries) {
          const node = entry.target as HTMLElement;
          const id = node.dataset.row;
          const height = entry.borderBoxSize[0]?.blockSize ?? node.offsetHeight;
          if (!id || !height || height === prev.get(id)) continue;
          if (next === prev) next = new Map(prev);
          next.set(id, height);
        }
        return next;
      });
    });
    // Keep the first previously visible row still, including a jump to the last rows
    // where even part of the visible window used to be a gap.
    const previous = mounted.current;
    const scroller = getComputedStyle(list).overflowY === 'visible' ? list.parentElement! : list;
    const viewport = scroller.getBoundingClientRect();
    let correction = 0;
    let delta = 0;
    let seeking = !!listRef && previous.size > 0;
    for (const node of list.children) {
      const id = (node as HTMLElement).dataset.row;
      if (id === undefined) continue;
      observer.observe(node);
      if (!seeking) continue;
      const box = node.getBoundingClientRect();
      if (previous.has(id)) {
        if (box.bottom - delta > viewport.top) {
          if (box.top - delta < viewport.bottom) correction = delta;
          seeking = false;
        }
      } else {
        delta += box.height - estimates.get(id)!;
        if (box.bottom - delta <= viewport.top) correction = delta;
      }
    }
    mounted.current = new Set(estimates.keys());
    if (Math.abs(correction) >= 0.5)
      scroller.scrollTo({ top: scroller.scrollTop + correction, behavior: 'instant' });
    return () => observer.disconnect();
  });

  return (
    <div
      ref={ref}
      className={listRef ? 'lr-scroll lr-stops' : 'lr-scroll'}
      onFocus={(e) => focus(e.target.closest<HTMLElement>('[data-row]')?.dataset.row)}
    >
      {nodes.length ? nodes : empty}
    </div>
  );
}
