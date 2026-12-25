import type { ReactNode } from 'react';
import { Check } from 'lucide-react';
import './list-row.css';

// A row of the list, a conversation's, a group's or a driver's on Today's Routes: whom it's with,
// when it was last written in, what was written last, and what else it shows below that; while it
// waits, how long, and a check beside it that marks it done without a reply, named by whom it's
// with.

export function ListRow({
  id,
  className,
  selected,
  waits,
  face,
  name,
  time,
  wait,
  line,
  below,
  open,
  warm,
  done,
}: {
  /** What it is of: a conversation, a group or a driver, by its ID. */
  id: string;
  /** What kind of row it is, beside `convo`. */
  className?: string;
  selected: boolean;
  waits: boolean;
  face: ReactNode;
  name: ReactNode;
  /** When it was last written in. */
  time?: ReactNode;
  /** How long it has waited, while it waits. */
  wait?: ReactNode;
  /** What was written last, or who is writing. */
  line?: ReactNode;
  below?: ReactNode;
  open: () => void;
  /** Reads what it opens before it's opened, as it's pointed at or reached. */
  warm?: () => void;
  /** Marks it done, while it waits, named by whom it's with. */
  done?: { whom: string; run: () => void };
}) {
  const classes = ['convo', className, selected && 'selected', waits && 'waits'];
  return (
    <li className={classes.filter(Boolean).join(' ')} data-row={id}>
      <button
        className="convo-open"
        aria-current={selected || undefined}
        onClick={open}
        onPointerEnter={warm}
        onFocus={warm}
      >
        {face}
        <span className="convo-body">
          <span className="line1">
            <strong>{name}</strong>
            {time && <time>{time}</time>}
          </span>
          {(line || wait) && (
            <span className="line2">
              {line}
              {wait}
            </span>
          )}
          {below && <span className="line3">{below}</span>}
        </span>
      </button>
      {waits && done && (
        <button className="convo-done" aria-label={`Done: ${done.whom}`} onClick={done.run}>
          <Check size={16} />
        </button>
      )}
    </li>
  );
}
