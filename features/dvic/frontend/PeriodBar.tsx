import { ChevronLeft, ChevronRight } from 'lucide-react';
import type { DspView } from '../../../core/accounts/api/index.js';
import type { DvicStatus } from '../api/index.js';
import { addDays } from '../../../core/shell/frontend/lib/calendar.js';
import { time } from '../../../core/shell/frontend/lib/format.js';
import { earliestDay } from './chosen-view.js';
import { inspectionDate, weekStart, type publication } from './dvic.js';
import type { useDvicView } from './useDvicView.js';

/** The week shown and the ways to another, beside the station and its last sync. */
export function PeriodBar({
  view,
  status,
  published: { completed, checked },
  dvic: { start, end, day, tab, today, latestDate, selectWeek },
}: {
  view: DspView;
  status: DvicStatus | undefined;
  published: ReturnType<typeof publication>;
  dvic: ReturnType<typeof useDvicView>;
}) {
  return (
    <div className="dvic-period">
      <div className="dvic-date-controls" role="group" aria-label="Inspection week">
        <span className="muted">Inspection dates</span>
        <button
          className="icon-button"
          aria-label="Previous week"
          disabled={!status || start <= earliestDay}
          onClick={() => selectWeek(addDays(start, -7))}
        >
          <ChevronLeft size={16} />
        </button>
        <span className="dvic-week-label">
          {status ? `${inspectionDate(start)} – ${inspectionDate(end)}` : '—'}
        </span>
        <button
          className="icon-button"
          aria-label="Next week"
          disabled={!status || end >= today}
          onClick={() => selectWeek(addDays(start, 7))}
        >
          <ChevronRight size={16} />
        </button>
        <button
          disabled={!status || start === weekStart(latestDate ?? today)}
          onClick={() => selectWeek(latestDate ?? today)}
          title="The most recent collected week"
        >
          Latest
        </button>
        <button
          disabled={!status || (start === weekStart(today) && (tab === 'week' || day === today))}
          onClick={() => selectWeek(today, today)}
          title="Today's inspections"
        >
          Today
        </button>
      </div>
      <span className="dvic-freshness">
        {status?.station || view.profile.stationCode}
        {completed || checked
          ? ' · Synced ' + time(completed || checked, view.dsp.timezone)
          : ' · No completed sync yet'}
      </span>
    </div>
  );
}
