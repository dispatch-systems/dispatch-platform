import { AlarmClock } from 'lucide-react';
import type { WidgetProps } from '../../../../core/shell/frontend/runtime/slots.js';
import { useCollectionUpdates } from '../../../../core/collection/frontend/live-collection.js';
import { dspHash } from '../../../../core/shell/frontend/runtime/navigation.js';
import { localDate } from '../../../../core/shell/frontend/lib/day.js';
import {
  WidgetCount,
  WidgetFooter,
  WidgetLink,
  WidgetList,
  WidgetNote,
  WidgetPill,
  WidgetRow,
  WidgetValue,
  WidgetZero,
  widgetFit,
} from '../../../../core/shell/frontend/ui/Widget.js';
import { useMealComparison, usePaycomSettings } from '../../api/client.js';
import { mealPageUrl } from '../../api/urls.js';
import type { MealEmployee } from '../../api/index.js';
import { cortexClock, displayMeal, parseClock, personName } from '../meal-breaks.js';

/** How long after the last minute on time an IN DAY punch came: +14m, +1h 5m, +2h. */
function lateBy(minutes: number) {
  const hours = Math.floor(minutes / 60);
  const rest = minutes % 60;
  return `+${hours ? `${hours}h` : ''}${hours && rest ? ' ' : ''}${rest || !hours ? `${rest}m` : ''}`;
}

/**
 * Today's late DAs, as Meal Breaks' Late DAs lists them by the DSP's own rule, latest in first, at
 * any size from one cell to four by four: the count in one column, with their names under it from
 * two rows; each one's IN DAY time from two columns, their department from three by two, and how
 * late from four. From two columns by two it says when Paycom was read, and none late has its
 * check only once that was after the late time. It opens Meal Breaks on today with Late DAs.
 */
export function LateDasWidget({ columns, rows, view }: WidgetProps) {
  // A run that ends, wherever it started, shows here at once, as it does on Timecard.
  useCollectionUpdates();
  const today = localDate(view.dsp.timezone);
  const settings = usePaycomSettings();
  const read = useMealComparison(mealPageUrl(today, '', 'late', 'inDay', true, 0, 'all'));
  const late = read.data?.date === today ? read.data : undefined;
  const failed = settings.error || read.error;
  const rule = settings.data?.late.time;
  // When Paycom was read today: the pay period's newest reading may be an earlier day's.
  const reading = cortexClock(late?.paycomCollectedAt ?? null, today, view.dsp.timezone);
  const paycom = reading?.day === 0 ? reading : null;
  const { narrow, tall, detail, wide } = widgetFit({ columns, rows });
  const lateRows = late?.rows ?? [];
  return (
    <WidgetLink
      href={dspHash(view.dsp.id, 'paycom', { late: today })}
      columns={columns}
      rows={rows}
      icon={AlarmClock}
      label="Late DAs"
      short="Late"
      day={today}
    >
      {failed ? (
        <WidgetNote>{failed}</WidgetNote>
      ) : !late || !settings.data || !rule ? null : !lateRows.length ? (
        !paycom || !late.counts.all ? (
          <WidgetNote>No Paycom punches yet</WidgetNote>
        ) : (
          <WidgetZero label="late" early={paycom.minute < (parseClock(rule) ?? 0)}>
            {!narrow && tall && `Paycom ${paycom.label}`}
          </WidgetZero>
        )
      ) : (
        <>
          {narrow && <WidgetCount count={lateRows.length} label="late" />}
          {(!narrow || tall) && (
            <WidgetList>
              {lateRows.map((row) => (
                <Late
                  key={row.id}
                  row={row}
                  name={personName(row.name, settings.data!.nameOrder)}
                  rule={rule}
                  brief={narrow}
                  detail={detail}
                  by={wide}
                />
              ))}
            </WidgetList>
          )}
          {!narrow && tall && (
            <WidgetFooter>
              {lateRows.length} late{paycom && ` · Paycom ${paycom.label}`}
            </WidgetFooter>
          )}
        </>
      )}
    </WidgetLink>
  );
}

/** A late DA's row: their name alone, `brief`, in one column; else their IN DAY time too. */
function Late({
  row,
  name,
  rule,
  brief,
  detail,
  by,
}: {
  row: MealEmployee;
  name: string;
  rule: string;
  brief: boolean;
  detail: boolean;
  by: boolean;
}) {
  const inDay = displayMeal(row).paycom.inDay;
  const from = parseClock(rule);
  return (
    <WidgetRow
      title={name}
      detail={detail && row.paycom?.department}
      person={detail ? name : undefined}
    >
      {!brief && inDay && (
        <>
          {by && from !== null && <WidgetPill>{lateBy(inDay.minute - from + 1)}</WidgetPill>}
          <WidgetValue>{inDay.label}</WidgetValue>
        </>
      )}
    </WidgetRow>
  );
}
