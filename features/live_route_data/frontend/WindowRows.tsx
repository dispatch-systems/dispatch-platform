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
// Expanded stops and the initial route anchor need real nodes for their scroll effects.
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
  // Old disclosures must never contribute their expanded height to a spacer.
  const [sizes, setSizes] = useState(new Map<string, number>());
  const [expanded, setExpanded] = useState<{ id: string; height: number }>();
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

  useLayoutEffect(() => {
    const list = ref.current;
    if (!list || small) return;
    const observer = new ResizeObserver((entries) => {
      for (const entry of entries) {
        const node = entry.target as HTMLElement;
        const id = node.dataset.row;
        if (id && node.dataset.active === 'true') {
          const height = entry.borderBoxSize[0]?.blockSize ?? node.offsetHeight;
          setExpanded((prev) =>
            prev?.id === id && prev.height === height ? prev : { id, height },
          );
        }
      }
      setSizes((prev) => {
        let next = prev;
        for (const entry of entries) {
          const node = entry.target as HTMLElement;
          const id = node.dataset.row;
          const height = entry.borderBoxSize[0]?.blockSize ?? node.offsetHeight;
          if (!id || !height || node.dataset.active === 'true' || height === prev.get(id)) continue;
          if (node.querySelector('.lr-disclosure[inert]')?.getAnimations().length) continue;
          if (next === prev) next = new Map(prev);
          next.set(id, height);
        }
        return next;
      });
    });
    for (const node of list.children) if (node.hasAttribute('data-row')) observer.observe(node);
    return () => observer.disconnect();
  });

  const focusIndex = focused ? rows.findIndex((row) => keyOf(row) === focused) : -1;
  const nodes: ReactNode[] = [];
  let offset = 0;
  let gap = 0;
  for (const [index, row] of rows.entries()) {
    const key = keyOf(row);
    const height =
      selected === row && expanded?.id === key
        ? expanded.height
        : (sizes.get(key) ?? estimate(row));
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
    if (gap) nodes.push(<div key={'gap:' + index} style={{ height: gap }} aria-hidden="true" />);
    gap = 0;
    nodes.push(<Fragment key={'row:' + key}>{children(row)}</Fragment>);
  }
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
