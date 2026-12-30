import { useMemo } from 'react';
import { ArrowRight, X } from 'lucide-react';
import { useStopPopup, type FleetView } from '../api/client.js';
import type { LivePopupParcel, LiveStopPopup, LiveStopSummary } from '../api/index.js';
import { Notes, pkgCount } from './StopDetails.js';
import type { demo } from './demo.js';
import { issueLabel, type FleetPoint } from './fleet-points.js';
import {
  type Clock,
  distanceFeet,
  FAR_SCAN_FEET,
  formatDistance,
  formatOutcome,
  formatReason,
  issueCode,
  issueNames,
  parseTote,
  states,
  stopLocations,
  valid,
} from './model.js';
import './fleet-card.css';

function example(sample: ReturnType<typeof demo>, point: FleetPoint): LiveStopPopup | undefined {
  const { id, state } = point;
  const driver = sample.drivers.find((d) => d.id === point.driver.id);
  const stop = driver && sample.route(driver).stops.find((s) => s.id === id);
  if (!stop) return;
  const { groups, animal } = stopLocations(stop);
  const locations = new Map(
    groups.flatMap((g) => g.packages.map((p) => [p, g.index + ' · ' + g.address] as const)),
  );
  let feet: number | null = null;
  let executedAt: number | null = null;
  for (const p of stop.packages) {
    const pickup = p.task === 'PICK_UP';
    const matches =
      state === 'issue'
        ? p.status === 'issue'
        : point.pickup
          ? p.status === 'picked_up'
          : !pickup && p.status === 'delivered';
    if (matches && p.executedAt != null)
      executedAt = Math.max(executedAt ?? p.executedAt, p.executedAt);
    if (pickup || (p.status !== 'delivered' && p.status !== 'issue')) continue;
    const planned = p.plannedPosition ?? stop.position;
    if (valid(planned) && valid(p.position))
      feet = Math.max(feet ?? 0, distanceFeet(planned, p.position));
  }
  return {
    id,
    number: stop.number,
    state,
    updatedAt: sample.updatedAt,
    summary: {
      count: stop.packages.length,
      locations: groups.length,
      animal,
      feet,
      plannedAt: stop.plannedAt,
      expectedAt: stop.expectedAt,
      executedAt,
    },
    packages: stop.packages.map((p) => ({
      ...p,
      status: p.status === 'picked_up' && p.task !== 'PICK_UP' ? 'left' : p.status,
      location: groups.length > 1 ? locations.get(p)! : null,
    })),
  };
}

function Facts({
  point,
  summary: s,
  time,
}: {
  point: FleetPoint;
  summary: LiveStopSummary;
  time: Clock;
}) {
  const left = point.state === 'left';
  const at = left ? s.expectedAt : s.executedAt;
  const label = left
    ? 'Expected'
    : point.state === 'issue'
      ? 'Attempted'
      : point.pickup
        ? 'Picked up'
        : 'Delivered';
  return (
    <div className="lr-card-facts">
      {at != null && (
        <div>
          {label}
          <b>{time(at)}</b>
        </div>
      )}
      {s.plannedAt != null && (
        <div>
          Planned<b>{time(s.plannedAt)}</b>
        </div>
      )}
      {s.feet != null ? (
        <div>
          {s.count > 1 ? 'Farthest' : 'Distance'}
          <b data-far={s.feet >= FAR_SCAN_FEET || undefined}>{formatDistance(s.feet)}</b>
        </div>
      ) : s.locations > 1 ? (
        <div>
          Locations<b>{s.locations}</b>
        </div>
      ) : null}
    </div>
  );
}

function reason(value: string) {
  return issueNames.get(issueCode(value)) ?? formatReason(value);
}

function Packages({ items }: { items: LivePopupParcel[] }) {
  return (
    <div className="lr-card-parcels">
      {items.map((item, i) => {
        const tote = parseTote(item.tote);
        return (
          <div className="lr-card-parcel" key={i}>
            {item.location && item.location !== items[i - 1]?.location && (
              <strong>{item.location}</strong>
            )}
            <div className="lr-line">
              <span>{item.tracking || 'Package'}</span>
              {item.driverAid && <b>{item.driverAid}</b>}
            </div>
            <div className="lr-outcome" data-state={item.status}>
              {tote && (
                <>
                  <i style={{ background: tote.color }} />
                  {tote.label}
                </>
              )}
              {(item.status === 'delivered' ||
                item.status === 'issue' ||
                item.status === 'picked_up') && (
                <b>
                  {item.status === 'issue' && item.reason
                    ? reason(item.reason)
                    : formatOutcome(item)}
                </b>
              )}
            </div>
          </div>
        );
      })}
    </div>
  );
}

function Instructions({ items }: { items: LivePopupParcel[] }) {
  const byLocation = new Map<string | null, { codes: Set<string>; notes: Set<string> }>();
  for (const item of items) {
    if (!item.notes.length && !item.accessCodes.length) continue;
    let group = byLocation.get(item.location);
    if (!group) {
      group = { codes: new Set(), notes: new Set() };
      byLocation.set(item.location, group);
    }
    for (const code of item.accessCodes) group.codes.add(code);
    for (const note of item.notes) group.notes.add(note);
  }
  return Array.from(byLocation, ([location, group]) => (
    <div key={location ?? ''}>
      {location && <strong>{location}</strong>}
      <Notes notes={[...group.notes]} accessCodes={[...group.codes]} />
    </div>
  ));
}

export function FleetCard({
  point,
  data,
  updates,
  ready,
  sample,
  time,
  close,
  open,
}: {
  point: FleetPoint;
  data: FleetView;
  updates: EventTarget;
  ready: boolean;
  sample: ReturnType<typeof demo> | null;
  time: Clock;
  close: () => void;
  open: () => void;
}) {
  const { driver, id, number, state } = point;
  const simulated = useMemo(() => sample && example(sample, point), [sample, point]);
  const live = useStopPopup(data, driver.id, driver.assignmentAt, id, updates, ready);
  const answer = simulated ?? live;
  const popup = answer?.number === number && answer.state === state ? answer : undefined;
  const status = point.exceptions?.length
    ? [...new Set(point.exceptions.map((p) => (p.reason ? reason(p.reason) : issueLabel(p))))].join(
        ' · ',
      )
    : point.reason
      ? reason(point.reason)
      : states[state];
  const count = popup && pkgCount(popup.summary.count);
  return (
    <div className="lr-card-space">
      <section className="lr-fleet-card" aria-label={'Stop ' + number} data-state={state}>
        <button type="button" aria-label="Close" onClick={close}>
          <X size={16} />
        </button>
        <div className="lr-line lr-card-head">
          <span className="lr-face">{number}</span>
          <div>
            <b>{point.address || 'Stop ' + number}</b>
            <small>{[driver.route, driver.name].filter(Boolean).join(' · ')}</small>
          </div>
        </div>
        <div className="lr-card-scroll">
          {(!popup ||
            state === 'issue' ||
            (state === 'left' ? popup.summary.expectedAt : popup.summary.executedAt) == null) && (
            <div
              className="lr-card-status"
              data-detailed={state === 'issue' && !!popup?.packages.length}
            >
              {status}
            </div>
          )}
          {popup && (
            <>
              <Facts point={point} summary={popup.summary} time={time} />
              {popup.summary.animal && <b className="lr-animal">Animal present</b>}
              <Instructions items={popup.packages} />
              <div className="lr-card-count">
                <b>{count}</b>
                {popup.packages.some((p) => p.driverAid) && <span>DAN</span>}
              </div>
              <Packages items={popup.packages} />
            </>
          )}
        </div>
        <div className="lr-card-actions">
          {count && <b>{count}</b>}
          <button type="button" onClick={open}>
            Open route <ArrowRight size={15} />
          </button>
        </div>
      </section>
    </div>
  );
}
