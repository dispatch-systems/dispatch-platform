import { useState } from 'react';
import { Minus, Pencil, Plus, X } from 'lucide-react';
import { Popover } from '../../../../../core/shell/frontend/ui/index.js';
import { useSaveChanges } from '../../../../../core/shell/frontend/runtime/useSaveChanges.js';
import {
  clock,
  duration,
  inputTime,
  plannedDeadline,
  shortBy,
  validStart,
  type ClockChanges,
  type Projection,
} from './hours.js';

// A late row may have room only above it. Measure only the editor that's open,
// including when the shortfall appears or disappears as the time changes.
function placeEditor(form: HTMLFormElement | null) {
  const panel = form?.closest<HTMLElement>('.wh-panel');
  const anchor = panel?.closest('.wh-editor');
  if (!panel || !anchor) return;
  const position = () => {
    const { top, bottom } = anchor.getBoundingClientRect();
    const below = window.innerHeight - bottom;
    panel.classList.toggle('wh-above', below < panel.offsetHeight + 12 && top > below);
  };
  position();
  const resize = new ResizeObserver(position);
  resize.observe(panel);
  window.addEventListener('resize', position);
  return () => {
    resize.disconnect();
    window.removeEventListener('resize', position);
  };
}

export function PlannedStart({
  row,
  group,
  changes,
  onSet,
}: {
  row?: Projection;
  group: number | null;
  changes: ClockChanges;
  onSet: (minute: number | null) => void;
}) {
  const [open, setOpen] = useState(false);
  const [value, setValue] = useState<number | null>(null);
  const current = row ? row.start : group;
  const label = row ? row.driver.name + ' planned clock-in' : 'Planned clock-in';
  const text = current === null ? (row ? 'Set time' : 'Schedule') : clock(current);
  const valid = value !== null && validStart(value, changes);
  const due =
    row && row.remaining !== null && valid ? plannedDeadline(value, row.remaining, changes) : null;
  const shortfall = shortBy(row?.driver.shiftEnd ?? null, due, changes);
  const { leave, asking } = useSaveChanges({
    dirty: open && value !== (current ?? 570),
    saveable: valid,
    save: async () => {
      if (!valid) return false;
      onSet(value);
      return true;
    },
    above: true,
  });
  const close = () => {
    if (!asking) leave(() => setOpen(false));
  };
  const reset =
    row && !row.scheduled
      ? 'Clear time'
      : row && group !== null
        ? 'Use ' + clock(group)
        : 'Use schedule';
  const save = (time: number | null) => {
    onSet(time);
    setOpen(false);
  };
  const move = (minutes: number) => setValue(((value ?? current ?? 570) + minutes + 1440) % 1440);
  return (
    <Popover
      className="wh-editor"
      panelClassName="wh-panel"
      triggerClassName={`wh-start${(row ? row.planned : group !== null) ? ' wh-custom' : ''}`}
      label={label}
      trigger={
        <>
          {text}
          <Pencil size={13} />
        </>
      }
      open={open}
      onRequestOpen={() => {
        setValue(current ?? 570);
        setOpen(true);
      }}
      onRequestClose={close}
    >
      <form
        ref={placeEditor}
        onSubmit={(event) => {
          event.preventDefault();
          if (valid) save(value);
        }}
      >
        <div className="wh-line">
          <strong>{row?.driver.name ?? label}</strong>
          <button type="button" className="wh-plain" aria-label="Close" onClick={close}>
            <X size={16} />
          </button>
        </div>
        {row?.scheduled && (
          <small>
            {clock(row.driver.shiftStart)} – {clock(row.driver.shiftEnd)}
          </small>
        )}
        <div className="wh-step">
          <button type="button" aria-label="15 minutes earlier" onClick={() => move(-15)}>
            <Minus size={14} />
          </button>
          <input
            type="time"
            aria-label="Clock-in time"
            required
            aria-invalid={!valid}
            value={value === null ? '' : inputTime(value)}
            onChange={(event) => {
              const stamp = event.currentTarget.valueAsNumber;
              setValue(Number.isFinite(stamp) ? Math.floor(stamp / 60000) : null);
            }}
          />
          <button type="button" aria-label="15 minutes later" onClick={() => move(15)}>
            <Plus size={14} />
          </button>
        </div>
        {row && (
          <div className="wh-result">
            <div className="wh-line">
              Clock out by<strong>{clock(due)}</strong>
            </div>
            {shortfall > 0 && (
              <div className="wh-line wh-risk">
                Short by<strong>{duration(shortfall)}</strong>
              </div>
            )}
          </div>
        )}
        <div className="wh-line">
          <button type="button" className="wh-plain" onClick={() => save(null)}>
            {reset}
          </button>
          <button className="primary" disabled={!valid}>
            Set time
          </button>
        </div>
      </form>
      {asking}
    </Popover>
  );
}
