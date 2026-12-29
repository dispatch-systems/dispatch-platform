import { useLayoutEffect, useRef, useState } from 'react';
import { ChevronDown } from 'lucide-react';
import { Popover } from '../../../core/shell/frontend/ui/index.js';
import { issueNames } from './model.js';

export function ReasonFilters({
  counts,
  selected,
  change,
}: {
  counts: Map<string, number>;
  selected: string[];
  change: (next: string[]) => void;
}) {
  const group = useRef<HTMLDivElement>(null);
  const [limit, setLimit] = useState(3);
  const [open, setOpen] = useState(false);
  useLayoutEffect(() => {
    const map = group.current!.closest('.lr-map')!;
    const resize = () => {
      const width = map.clientWidth;
      setLimit(width < 370 ? 2 : width < 820 ? 3 : width < 1020 ? 4 : 6);
    };
    resize();
    const observer = new ResizeObserver(resize);
    observer.observe(map);
    return () => observer.disconnect();
  }, []);

  const codes = [...issueNames.keys()].filter((code) => counts.has(code));
  const more = [
    ...codes.slice(limit),
    ...[...counts.keys()].filter((code) => !issueNames.has(code)).sort(),
  ];
  const hidden = more.filter((code) => selected.includes(code)).length;
  const total = [...counts.values()].reduce((sum, count) => sum + count, 0);

  function choice(code: string, expanded = false) {
    const active = selected.includes(code);
    const name = issueNames.get(code);
    return (
      <button
        type="button"
        key={code}
        aria-pressed={active}
        title={name}
        onClick={() =>
          change(active ? selected.filter((item) => item !== code) : [...selected, code])
        }
      >
        {code}
        {expanded && name && name !== code && <span>{name}</span>}
        <b>{counts.get(code)}</b>
      </button>
    );
  }
  return (
    <div className="lr-reasons" ref={group} role="group" aria-label="Issue reasons">
      <button type="button" aria-pressed={!selected.length} onClick={() => change([])}>
        All <b>{total}</b>
      </button>
      {codes.slice(0, limit).map((code) => choice(code))}
      {more.length > 0 && (
        <Popover
          className="lr-reason-more"
          panelClassName="lr-reason-panel"
          label="More reasons"
          trigger={
            <>
              More {hidden > 0 && <b>{hidden}</b>}
              <ChevronDown size={14} />
            </>
          }
          open={open}
          onRequestOpen={() => setOpen(true)}
          onRequestClose={() => setOpen(false)}
        >
          {more.map((code) => choice(code, true))}
        </Popover>
      )}
    </div>
  );
}
