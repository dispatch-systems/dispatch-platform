import { useState } from 'react';
import { ChevronLeft, ChevronRight } from 'lucide-react';
import { addDays } from '../../../core/shell/frontend/lib/calendar.js';
import { useToday } from '../../../core/shell/frontend/runtime/useToday.js';
import { keepPaycomDate, keptPaycomDate, validPaycomDate as validDay } from './paycom-date.js';
import { DateField } from '../../../core/shell/frontend/ui/index.js';

// Collection accepts dates up to the DSP's business date, so a viewer in another
// timezone must see and select the DSP's day rather than their own. Only a past day is held:
// with none, the page shows today and moves on with it.
export function usePaycomDate(dspId: string, timezone: string) {
  const today = useToday(timezone);
  const [pastDay, setPastDay] = useState(() => keptPaycomDate(dspId, today));
  const date = pastDay && pastDay < today ? pastDay : today;
  const selectDate = (value: string) => {
    if (!validDay(value, today)) return;
    const day = value < today ? value : undefined;
    setPastDay(day);
    keepPaycomDate(dspId, day);
  };
  return { date, today, selectDate };
}

export function PaycomDateControls({
  date,
  today,
  onChange,
}: {
  date: string;
  today: string;
  onChange: (date: string) => void;
}) {
  const select = (value: string) => {
    if (validDay(value, today)) onChange(value);
  };
  return (
    <div className="paycom-date-controls paycom-date-controls-compact">
      <button
        className="icon-button"
        aria-label="Previous day"
        disabled={date <= '2000-01-01'}
        onClick={() => select(addDays(date, -1))}
      >
        <ChevronLeft size={16} />
      </button>
      <DateField
        label="Paycom date"
        value={date}
        min="2000-01-01"
        max={today}
        today={today}
        onChange={select}
      />
      <button
        className="icon-button"
        aria-label="Next day"
        disabled={date >= today}
        onClick={() => select(addDays(date, 1))}
      >
        <ChevronRight size={16} />
      </button>
      <button disabled={date === today} onClick={() => select(today)}>
        Today
      </button>
    </div>
  );
}
