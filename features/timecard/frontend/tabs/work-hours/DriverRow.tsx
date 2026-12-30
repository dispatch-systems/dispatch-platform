import { memo } from 'react';
import { ChevronRight, CircleAlert, TriangleAlert } from 'lucide-react';
import { addDays } from '../../../../../core/shell/frontend/lib/calendar.js';
import { dateFormatter } from '../../../../../core/shell/frontend/lib/date-format.js';
import { PlannedStart } from './PlannedStart.js';
import { clock, duration, limit, type Projection } from './hours.js';

const issues = {
  unmatched: 'No Paycom match',
  incomplete: 'Incomplete history',
  punch: 'Check punches',
};
function Status({ row }: { row: Projection }) {
  const { driver, blocked, remaining, shortfall } = row;
  if (driver.issue)
    return (
      <small className="wh-risk">
        <CircleAlert size={13} />
        {issues[driver.issue]}
      </small>
    );
  if (blocked)
    return (
      <small className="wh-danger">
        <CircleAlert size={13} />
        {remaining !== null && remaining < 0 ? duration(-remaining) + ' over' : 'At limit'}
      </small>
    );
  if (shortfall)
    return (
      <small className="wh-risk">
        <TriangleAlert size={13} />
        At risk
      </small>
    );
  if (!row.scheduled)
    return (
      <small>
        {driver.assignment === 'backup'
          ? 'Backup'
          : driver.assignment === 'off'
            ? 'Off today'
            : 'Unscheduled'}
      </small>
    );
  return null;
}

function Deadline({ row, checkStart }: { row: Projection; checkStart: boolean }) {
  const { driver, done, blocked, active, due, remaining } = row;
  if (driver.issue || row.uncertain) return <span className="wh-risk">Review</span>;
  if (done)
    return (
      <>
        {clock(driver.clockOut)}
        <small>Clocked out</small>
      </>
    );
  if (blocked)
    return (
      <span className="wh-danger">{driver.clockIn !== null ? 'Clock out now' : 'No hours'}</span>
    );
  return (
    <>
      <strong className={row.shortfall ? 'wh-risk' : undefined}>{clock(due)}</strong>
      {checkStart && <small className="wh-risk">Check start</small>}
      {active && <small>{duration(remaining)} left</small>}
      {!active && driver.clockIn !== null && <small>On break</small>}
    </>
  );
}

const labelDay = dateFormatter('en-US', { weekday: 'short', day: 'numeric', timeZone: 'UTC' });
function Breakdown({ row, date }: { row: Projection; date: string }) {
  const { driver } = row;
  return (
    <tr className="wh-detail">
      <td colSpan={5}>
        <div className="wh-days">
          {driver.days.map((minutes, index) => {
            const today = index === 6;
            const day = addDays(date, index - 6);
            const value = today ? row.worked : minutes;
            return (
              <div key={day}>
                <small>{labelDay.format(new Date(day + 'T00:00:00Z'))}</small>
                {value === null ? (
                  <span className="wh-risk">—</span>
                ) : today && driver.clockIn === null && value === 0 ? (
                  '—'
                ) : value === 0 && !today ? (
                  'Off'
                ) : (
                  (today && row.active ? '≈ ' : '') + duration(value)
                )}
              </div>
            );
          })}
        </div>
        <div className="wh-summary">
          <span>
            Prior 6 days <strong>{duration(row.prior)}</strong>
          </span>
          <span>
            Max today <strong>{duration(row.capacity)}</strong>
          </span>
          {row.scheduled && (
            <span>
              Schedule{' '}
              <strong>
                {clock(driver.shiftStart)} – {clock(driver.shiftEnd)}
              </strong>
            </span>
          )}
        </div>
      </td>
    </tr>
  );
}

export const DriverRow = memo(function DriverRow({
  row,
  date,
  group,
  checkStart,
  expanded,
  toggle,
  setStart,
}: {
  row: Projection;
  date: string;
  group: number | null;
  checkStart: boolean;
  expanded: boolean;
  toggle: (id: string) => void;
  setStart: (id: string, value: number | null) => void;
}) {
  const { driver, total, active, blocked, start, shortfall } = row;
  const paycom = driver.clockIn !== null;
  return (
    <>
      <tr
        className={'wh-driver' + (expanded ? ' wh-open' : '')}
        onClick={(event) => {
          if (!(event.target as Element).closest('button,.wh-editor')) toggle(driver.id);
        }}
      >
        <td className="wh-name">
          <button className="wh-plain" aria-expanded={expanded} onClick={() => toggle(driver.id)}>
            <ChevronRight size={14} />
            {driver.name}
          </button>
          <Status row={row} />
        </td>
        <td className="wh-total">
          {total === null ? (
            '—'
          ) : (
            <>
              {active ? '≈ ' : ''}
              {duration(total)}
              <span className="wh-mobile"> / 60h</span>
              <span className="wh-track">
                <span
                  className={blocked ? 'wh-danger' : shortfall ? 'wh-risk' : undefined}
                  style={{ width: Math.min(100, (total * 100) / limit) + '%' }}
                />
              </span>
            </>
          )}
        </td>
        <td className="wh-start-cell">
          {paycom || blocked || driver.issue ? (
            clock(start)
          ) : (
            <PlannedStart
              changes={row.changes}
              group={group}
              row={row}
              onSet={(value) => setStart(driver.id, value)}
            />
          )}
          {start !== null && (
            <small className={paycom ? 'wh-verified' : undefined}>
              {paycom ? 'Paycom' : row.planned ? 'Planned' : 'Schedule'}
            </small>
          )}
        </td>
        <td className="wh-capacity">
          <strong className={blocked ? 'wh-danger' : undefined}>{duration(row.capacity)}</strong>
          {shortfall === null ? (
            <small className="wh-risk">Review</small>
          ) : (
            shortfall > 0 && <small className="wh-risk">{duration(shortfall)} short</small>
          )}
        </td>
        <td className="wh-due">
          <Deadline row={row} checkStart={checkStart} />
        </td>
      </tr>
      {expanded && <Breakdown row={row} date={date} />}
    </>
  );
});
