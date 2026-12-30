import { useImperativeHandle, useRef, useState, type Ref } from 'react';
import { Minus, Pencil, Plus, X } from 'lucide-react';
import { Popover } from '../../../../../core/shell/frontend/ui/index.js';
import { useUnsavedEdits } from '../../../../../core/shell/frontend/runtime/useUnsavedEdits.js';
import {
  clock,
  duration,
  inputTime,
  plannedDeadline,
  shortBy,
  uniqueTime,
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

type StartProps = {
  row?: Projection;
  group: number | null;
  changes: ClockChanges;
  onSet: (minute: number | null) => void;
};

export function PlannedStart(props: StartProps) {
  const { row, group } = props;
  const [open, setOpen] = useState(false);
  const close = useRef<() => void>(null);
  const current = row ? row.start : group;
  const label = row ? row.driver.name + ' planned clock-in' : 'Planned clock-in';
  const text = current === null ? (row ? 'Set time' : 'Schedule') : clock(current);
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
      onRequestOpen={() => setOpen(true)}
      onRequestClose={() => close.current?.()}
    >
      <StartEditor {...props} ref={close} initial={current ?? 570} dismiss={() => setOpen(false)} />
    </Popover>
  );
}

// Only an open editor registers a guard or computes a preview.
function StartEditor({
  row,
  group,
  changes,
  onSet,
  ref,
  initial,
  dismiss,
}: StartProps & { ref: Ref<() => void>; initial: number; dismiss: () => void }) {
  const [value, setValue] = useState<number | null>(initial);
  const valid = value !== null && uniqueTime(value, changes);
  const due =
    row && row.remaining !== null && valid ? plannedDeadline(value, row.remaining, changes) : null;
  const shortfall = shortBy(row?.driver.shiftEnd ?? null, due, changes);
  const save = (time: number | null) => {
    onSet(time);
    dismiss();
  };
  const { leave, asking } = useUnsavedEdits({
    dirty: value !== initial,
    saveable: valid,
    save: () => {
      if (valid) save(value);
      return Promise.resolve(valid);
    },
    discard: dismiss,
  });
  const close = () => {
    if (!asking) leave(dismiss);
  };
  useImperativeHandle(ref, () => close);
  const reset =
    row && !row.scheduled
      ? 'Clear time'
      : row && group !== null
        ? 'Use ' + clock(group)
        : 'Use schedule';
  const move = (minutes: number) => setValue(((value ?? initial) + minutes + 1440) % 1440);
  return (
    <>
      <form
        ref={placeEditor}
        onSubmit={(event) => {
          event.preventDefault();
          if (valid) save(value);
        }}
      >
        <div className="wh-line">
          <strong>{row?.driver.name ?? 'Planned clock-in'}</strong>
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
              Clock out by<strong>{due === null && valid ? 'Review' : clock(due)}</strong>
            </div>
            {shortfall === null ? (
              <div className="wh-line wh-risk">
                Short by<strong>Review</strong>
              </div>
            ) : (
              shortfall > 0 && (
                <div className="wh-line wh-risk">
                  Short by<strong>{duration(shortfall)}</strong>
                </div>
              )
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
    </>
  );
}
