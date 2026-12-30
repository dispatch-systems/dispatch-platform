import {
  memo,
  useEffect,
  useState,
  useLayoutEffect,
  useSyncExternalStore,
  type RefObject,
} from 'react';
import { createPortal } from 'react-dom';
import { Package } from 'lucide-react';
import type { LiveStop } from '../../api/index.js';
import type { HoverStore } from '../hover.js';
import { formatDistance, valid, type DeliveryScan, type StopLocationGroup } from '../model.js';
import type { MarkerRecord, Markers } from './markers.js';

function ReadingAge({ at }: { at: number }) {
  const [now, setNow] = useState(Date.now);
  useEffect(() => {
    const timer = setInterval(() => setNow(Date.now()), 60_000);
    return () => clearInterval(timer);
  }, []);
  const minutes = Math.max(0, Math.floor((now - at) / 60_000));
  return (
    <small>
      Last seen {minutes >= 60 && Math.floor(minutes / 60) + 'h '}
      {minutes % 60}m ago
    </small>
  );
}

export const MapTooltips = memo(function MapTooltips({
  hover,
  stop,
  cardKey,
  groups,
  multiLocation,
  scans,
  focusLoc,
  onHoverLoc,
  onToggleLoc,
  byId,
  overlay,
  syncRef,
}: {
  hover: HoverStore;
  stop?: LiveStop;
  cardKey?: string;
  groups: StopLocationGroup[];
  multiLocation: boolean;
  scans: DeliveryScan[];
  focusLoc?: string;
  onHoverLoc: (key?: string) => void;
  onToggleLoc: (key: string) => void;
  byId: Markers;
  overlay: HTMLDivElement;
  syncRef: RefObject<() => void>;
}) {
  const stopId = stop?.id;
  const hoveredId = useSyncExternalStore(hover.subscribe, hover.get);
  const tips: MarkerRecord[] = [];
  if (stopId) {
    const active = byId.get(stopId);
    if (active && active.kind === 'stop') tips.push(active);
  }
  if (hoveredId && hoveredId !== stopId && hoveredId !== cardKey) {
    const hovered = byId.get(hoveredId);
    if (hovered && (hovered.kind !== 'van' || hovered.lastSeen != null)) tips.push(hovered);
  }
  const singlePlanned =
    stop && !multiLocation
      ? (groups[0]?.planned ?? (valid(stop.position) ? stop.position : null))
      : null;
  const showSinglePlanned = !!(singlePlanned && scans.length);
  const plannedGroups = multiLocation ? groups.filter((g) => valid(g.planned)) : [];

  useLayoutEffect(() => {
    syncRef.current();
  }, [
    tips.length,
    stopId,
    hoveredId,
    byId,
    groups,
    multiLocation,
    scans,
    showSinglePlanned,
    syncRef,
  ]);

  if (!tips.length && !scans.length && !plannedGroups.length) return null;
  return createPortal(
    <>
      {tips.map((tip) => (
        <div
          key={tip.id}
          className="lr-tip-anchor"
          data-marker={tip.id}
          data-kind={tip.kind}
          style={{ zIndex: tip.id === hoveredId ? 8 : 7 }}
        >
          <span className="lr-tip" role="status">
            <span>
              {tip.title}
              {tip.lastSeen != null && <ReadingAge at={tip.lastSeen} />}
            </span>
            {tip.packages != null && (
              <>
                <Package size={13} />
                {tip.packages}
              </>
            )}
          </span>
        </div>
      ))}
      {showSinglePlanned && (
        <div className="lr-loc-anchor" data-loc="planned" style={{ zIndex: 6 }}>
          <span className="lr-loc-pill lr-loc-planned">Planned</span>
        </div>
      )}
      {plannedGroups.map((group) => {
        const hot = focusLoc === group.key;
        const dim = !!focusLoc && focusLoc !== group.key;
        return (
          <div
            key={`planned-${group.key}`}
            className="lr-loc-anchor"
            data-loc={`planned-${group.index - 1}`}
            data-dim={dim || undefined}
            style={{ zIndex: hot ? 8 : 6 }}
          >
            <button
              type="button"
              className="lr-loc-sq"
              data-hot={hot || undefined}
              aria-label={`Planned location ${group.index}: ${group.address}`}
              onPointerEnter={() => onHoverLoc(group.key)}
              onPointerLeave={() => onHoverLoc(undefined)}
              onClick={(e) => {
                e.stopPropagation();
                onToggleLoc(group.key);
              }}
            >
              {group.index}
            </button>
          </div>
        );
      })}
      {scans.map((scan, index) => {
        const hot = multiLocation && focusLoc === scan.locKey;
        const dim = multiLocation && !!focusLoc && focusLoc !== scan.locKey;
        return (
          <div
            key={`actual-${index}`}
            className="lr-loc-anchor"
            data-loc={`actual-${index}`}
            data-dim={dim || undefined}
            style={{ zIndex: hot ? 8 : 6 }}
          >
            {multiLocation ? (
              <button
                type="button"
                className="lr-loc-pill lr-loc-actual lr-loc-interactive"
                data-far={scan.far || undefined}
                data-hot={hot || undefined}
                onPointerEnter={() => onHoverLoc(scan.locKey)}
                onPointerLeave={() => onHoverLoc(undefined)}
                onClick={(e) => {
                  e.stopPropagation();
                  onToggleLoc(scan.locKey);
                }}
              >
                <span className="lr-loc-pill-num">{scan.locIndex}</span>
                <span>Actual{scan.feet != null ? ` · ${formatDistance(scan.feet)}` : ''}</span>
              </button>
            ) : (
              <span className="lr-loc-pill lr-loc-actual" data-far={scan.far || undefined}>
                Actual{scan.feet != null ? ` · ${formatDistance(scan.feet)}` : ''}
              </span>
            )}
          </div>
        );
      })}
    </>,
    overlay,
  );
});
