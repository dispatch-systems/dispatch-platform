import { RefreshCw, Settings2 } from 'lucide-react';
import type { DspView } from '../../../core/accounts/api/index.js';
import { summaryUrl, useSummary } from '../api/client.js';
import { navigate, settingsHash } from '../../../core/shell/frontend/runtime/navigation.js';
import { can } from '../../../core/shell/frontend/runtime/permissions.js';
import { inspectionDate, inspectionWeekday, isCollected } from './dvic.js';
import { ErrorBox, Header, Loading, Tabs } from '../../../core/shell/frontend/ui/index.js';
import { HostedTab } from '../../../core/shell/frontend/runtime/PageTabs.js';
import { DayDigest } from './tabs/day/DayDigest.js';
import { DvicFilters } from './DvicFilters.js';
import { InspectionDetail } from './InspectionDetail.js';
import { PeriodBar } from './PeriodBar.js';
import { SyncState } from './SyncState.js';
import { WeekGrid } from './tabs/week/WeekGrid.js';
import { usePublished } from './published.js';
import { useDvicSync } from './useDvicSync.js';
import { useDvicView } from './useDvicView.js';

export function DvicPage({ view }: { view: DspView }) {
  const collection = useDvicSync();
  const { status, running, sync } = collection;
  const dvic = useDvicView(view, status.data);
  const published = usePublished(status.data);
  const inspections = useSummary(
    status.data ? summaryUrl(dvic.start, dvic.end, dvic.search, dvic.vehicles, dvic.page) : '',
    published.publication,
  );
  const summary = inspections.data;
  const daySummary = summary?.days.find((item) => item.date === dvic.day);
  const counts = new Map(summary?.days.map((item) => [item.date, item.count]));
  const filtered = !!(dvic.query || dvic.vehicles);
  const collected = (date: string) => isCollected(status.data?.covered ?? [], date);
  const shown = dvic.tab === 'day' ? (daySummary?.count ?? 0) : (summary?.totalInspections ?? 0);
  const canCollect = can(view, 'dvic.collect');
  const settings = can(view, 'dvic.manage')
    ? settingsHash(view.dsp.id, 'collectors', view, { collection: 'dvic' })
    : undefined;
  return (
    <div className="dvic-page">
      <Header title="DVIC">
        {settings && (
          <button onClick={() => navigate(settings)}>
            <Settings2 size={16} />
            Collection settings
          </button>
        )}
        {canCollect && (
          <button
            className="primary"
            disabled={sync.busy || !!running}
            onClick={() => void sync.run(dvic.start)}
            title="Check the latest publication weeks and the week shown"
          >
            <RefreshCw size={16} />
            {sync.busy || running ? 'Syncing…' : 'Sync now'}
          </button>
        )}
      </Header>
      <PeriodBar view={view} status={status.data} published={published} dvic={dvic} />
      <SyncState collection={collection} canCollect={canCollect} />
      <Tabs
        label="DVIC views"
        value={dvic.tabs.open?.id ?? dvic.tab}
        onChange={(id) => dvic.tabs.change(id, (own) => dvic.setTab(own as 'day' | 'week'))}
        onIntent={dvic.tabs.warm}
        items={dvic.tabs.items}
        links={dvic.tabs.links}
      />
      {dvic.tabs.open ? (
        <HostedTab tab={dvic.tabs.open} />
      ) : (
        <>
          {dvic.tab === 'day' && (
            <nav className="dvic-week-strip" aria-label="Inspection days">
              {dvic.days.map((date) => (
                <button
                  key={date}
                  disabled={date > dvic.today || summary === undefined}
                  aria-pressed={dvic.day === date}
                  onClick={() => dvic.selectDay(date)}
                >
                  <span>{inspectionWeekday(date)}</span>
                  <strong>{Number(date.slice(8))}</strong>
                  <small>
                    {summary === undefined || date > dvic.today
                      ? '—'
                      : counts.get(date) || collected(date)
                        ? (counts.get(date) ?? 0) + ' short'
                        : 'Not collected'}
                  </small>
                </button>
              ))}
            </nav>
          )}
          <DvicFilters
            query={dvic.query}
            vehicles={dvic.vehicles}
            onQueryChange={dvic.changeQuery}
            onVehiclesChange={dvic.changeVehicles}
          />
          <ErrorBox
            message={
              inspections.error
                ? (summary ? 'Showing previously loaded inspections. ' : '') + inspections.error
                : ''
            }
          />
          {inspections.error && <button onClick={inspections.refresh}>Retry inspections</button>}
          {summary === undefined ? (
            !inspections.error &&
            !status.error &&
            (status.paused || inspections.paused ? (
              <p className="muted">Inspections will load when you reconnect.</p>
            ) : (
              <Loading />
            ))
          ) : (
            <>
              {dvic.tab === 'day' ? (
                <>
                  <h2 className="dvic-day-heading">
                    {inspectionDate(dvic.day, true)}, {dvic.day.slice(0, 4)}
                  </h2>
                  <DayDigest
                    day={dvic.day}
                    summary={daySummary}
                    query={dvic.search}
                    publication={published.publication}
                    filtered={filtered}
                    collected={collected(dvic.day)}
                    onSelect={(row) => dvic.setSelected(row.id)}
                  />
                </>
              ) : (
                <WeekGrid
                  days={dvic.days}
                  summary={summary}
                  today={dvic.today}
                  collected={collected}
                  filtered={filtered}
                  page={dvic.page}
                  onPageChange={dvic.setPage}
                  onSelect={dvic.setSelected}
                />
              )}
              <footer className="dvic-footer">
                <span>
                  {dvic.tab === 'week'
                    ? "Each cell is the driver's inspection time that day. "
                    : 'Sorted shortest first. '}
                  Only inspections below the required duration are collected, so this is not a
                  completion rate. Dates and times are as reported by Amazon.
                </span>
                <span>
                  {shown} {shown === 1 ? 'record' : 'records'}
                  {dvic.tab === 'week' ? ' this week' : ''}
                </span>
              </footer>
            </>
          )}
        </>
      )}
      {dvic.selected && (
        <InspectionDetail
          id={dvic.selected}
          from={dvic.start}
          to={dvic.end}
          publication={published.publication}
          onClose={() => dvic.setSelected(undefined)}
          onSelect={dvic.setSelected}
        />
      )}
    </div>
  );
}
