import { useEffect, useMemo, useRef, useState } from 'react';
import { useUpdateState } from '../../../shell/frontend/runtime/navigation-state.js';

const PAGE = 50;
const LOAD_LIMIT = 5000;

/** Everything about one record: by reference, and by the name older events kept. */
export type Subject = { key: string; name: string };

/**
 * What the log is filtered by, and the read those filters ask for: its query and how many events.
 * Filters survive the page's automatic refresh, like the app's other tables.
 */
export function useAuditFilters() {
  const [area, setArea] = useUpdateState('audit-area', '');
  const [actor, setActor] = useUpdateState('audit-actor', '');
  const [range, setRange] = useUpdateState('audit-range', '30');
  const [search, setSearch] = useUpdateState('audit-search', '');
  const [within, setWithin] = useUpdateState('audit-dsp', '');
  const [subject, setSubject] = useUpdateState<Subject | null>('audit-subject', null);
  const [q, setQ] = useState(search.trim());
  const [limit, setLimit] = useUpdateState('audit-limit', PAGE);
  useEffect(() => {
    const timer = setTimeout(() => setQ(search.trim()), 250);
    return () => clearTimeout(timer);
  }, [search]);
  // A new filter starts from the first page; a restored one keeps its place.
  const filters = [area, actor, range, q, within, subject?.key, subject?.name].join('\n');
  const applied = useRef(filters);
  // The read happens before the reset effect renders again; never request a new
  // filter with the previous filter's expanded limit.
  const effectiveLimit = applied.current === filters ? limit : PAGE;
  useEffect(() => {
    if (applied.current !== filters) setLimit(PAGE);
    applied.current = filters;
  }, [filters, setLimit]);
  const query = useMemo(() => {
    const params = new URLSearchParams();
    if (area) params.set('area', area);
    if (actor) params.set('actor', actor);
    if (q) params.set('q', q);
    if (within) params.set('dsp', within);
    if (subject?.key) params.set('subject', subject.key);
    if (subject?.name) params.set('named', subject.name);
    if (range !== 'all') {
      // Whole hours keep the address stable between polls.
      const from = new Date(Date.now() - Number(range) * 86_400_000);
      from.setMinutes(0, 0, 0);
      params.set('from', from.toISOString());
    }
    return params;
  }, [area, actor, q, range, within, subject]);
  return {
    area,
    setArea,
    actor,
    setActor,
    range,
    setRange,
    search,
    setSearch,
    within,
    setWithin,
    subject,
    setSubject,
    filtered: Boolean(area || actor || q || within || subject || range !== 'all'),
    /** The search as typed is not in the query yet. */
    typing: search.trim() !== q,
    query,
    limit: effectiveLimit,
    canLoadMore: effectiveLimit < LOAD_LIMIT,
    loadMore: () => setLimit((value) => Math.min(LOAD_LIMIT, value + PAGE)),
  };
}
