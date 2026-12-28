import {
  memo,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  useSyncExternalStore,
  type ReactNode,
  type RefObject,
} from 'react';
import { createPortal } from 'react-dom';
import { ArrowLeft, Minus, Plus, Scan, Package } from 'lucide-react';
import {
  Map as MapLibreMap,
  type GeoJSONSource,
  type VectorSourceSpecification,
} from 'maplibre-gl';
import type { LiveDriver, LivePoint, LiveStop } from '../../api/index.js';
import type { FleetMode } from '../../api/client.js';
import { modeNames, type FleetPoint } from '../Overview.js';
import { useMapOverlay } from './useMapOverlay.js';
import type { HoverStore } from '../hover.js';
import {
  formatDistance,
  initials,
  nextStop,
  pace,
  paceLabel,
  stopLocations,
  stopState,
  valid,
  type DeliveryScan,
  type Pace,
  type StopLocationGroup,
  type StopState,
} from '../model.js';
import { AddressCard } from './AddressCard.js';
import { duration, focus, moveCamera, reveal, type CameraTarget } from './camera.js';
import { installMarkerIcons } from './marker-icon.js';
import {
  ACTIVE_MARKERS_SOURCE,
  DELIVERY_SOURCE,
  EMPTY_DELIVERY,
  EMPTY_GEOJSON,
  HOUSE_NUMBERS,
  OVERLAY_NUMBERS,
  MARKER_HIT_LAYERS,
  MARKERS_SOURCE,
  emptyStyle,
  streetStyle,
  type DeliveryCollection,
  type DeliveryFeature,
  type MarkerCollection,
  type MarkerFeature,
} from './style.js';
import { sampleBounds, tileSource, transformTileRequest } from './tiles.js';

type MarkerRecord = {
  id: string;
  kind: 'driver' | 'van' | 'stop';
  lngLat: [number, number];
  title: string;
  packages?: number;
  stop?: LiveStop;
  point?: FleetPoint;
  feature: MarkerFeature;
};

type FleetCamera = CameraTarget & {
  key: 'overview' | FleetMode;
  width: number;
  height: number;
};

type Props = {
  fixture: boolean;
  houseNumbersVersion: string | null;
  addressData: boolean;
  loading: boolean;
  mode: FleetMode;
  overview?: FleetPoint[];
  partial: boolean;
  selectPoint: (point?: FleetPoint) => void;
  selectedPoint?: FleetPoint;
  card: ReactNode;
  drivers: LiveDriver[];
  driver?: LiveDriver;
  stops: LiveStop[];
  stop?: LiveStop;
  focusLoc?: string;
  onHoverLoc: (key?: string) => void;
  onToggleLoc: (key: string) => void;
  hover: HoverStore;
  prepare: (id: string) => void;
  chooseDriver: (id?: string) => void;
  chooseStop: (stop: LiveStop) => void;
  legend: ReactNode;
};

const PACE_COLORS: Record<Pace, { color: string; textColor: string }> = {
  ahead: { color: '#088357', textColor: '#ffffff' },
  behind: { color: '#ffcf33', textColor: '#513601' },
  late: { color: '#d42f42', textColor: '#ffffff' },
  done: { color: '#2062e5', textColor: '#ffffff' },
  unknown: { color: '#687280', textColor: '#ffffff' },
};

const STATE_COLORS: Record<StopState, string> = {
  left: '#088357',
  issue: '#d42f42',
  completed: '#687280',
};

const darkTheme = () => document.documentElement.dataset.theme === 'dark';

function stopDiameter(zoom: number) {
  if (zoom <= 12.5) return 17;
  if (zoom >= 18) return 27;
  if (zoom < 14.5) return 17 + ((zoom - 12.5) / 2) * 4;
  if (zoom < 16.5) return 21 + ((zoom - 14.5) / 2) * 4;
  return 25 + ((zoom - 16.5) / 1.5) * 2;
}

function positionTip(
  node: HTMLElement,
  x: number,
  y: number,
  width: number,
  height: number,
  size: number,
) {
  node.style.transform = 'translate3d(' + x + 'px,' + y + 'px,0)';
  node.style.setProperty('--pin-size', size.toFixed(1) + 'px');
  node.dataset.below = String(y < 94 || (width < 540 && y < height - 82));
  node.dataset.side = x > 268 ? 'left' : x < width - 268 ? 'right' : '';
  node.style.setProperty('--tip-offset', Math.max(118 - x, Math.min(width - 118 - x, 0)) + 'px');
}

function buildActiveGeoJson(
  byId: Map<string, MarkerRecord>,
  stopId?: string,
  hoveredId?: string,
): MarkerCollection {
  const features: MarkerFeature[] = [];
  if (stopId) {
    const active = byId.get(stopId);
    if (active && active.kind === 'stop') features.push(active.feature);
  }
  if (hoveredId && hoveredId !== stopId) {
    const hovered = byId.get(hoveredId);
    if (hovered && hovered.kind !== 'van') features.push(hovered.feature);
  }
  return features.length ? { type: 'FeatureCollection', features } : EMPTY_GEOJSON;
}

function buildDeliveryGeoJson(scans: DeliveryScan[], focusLoc?: string): DeliveryCollection {
  if (!scans.length) return EMPTY_DELIVERY;
  const features: DeliveryFeature[] = [];
  for (const scan of scans) {
    const actual: [number, number] = [scan.point.longitude, scan.point.latitude];
    const color = scan.far ? '#d42f42' : '#088357';
    const opacity = !focusLoc || focusLoc === scan.locKey ? 1 : 0.2;
    if (scan.planned) {
      const planned: [number, number] = [scan.planned.longitude, scan.planned.latitude];
      features.push({
        type: 'Feature',
        geometry: { type: 'LineString', coordinates: [planned, actual] },
        properties: { color, opacity },
      });
    }
    features.push({
      type: 'Feature',
      geometry: { type: 'Point', coordinates: actual },
      properties: { color, opacity },
    });
  }
  return features.length ? { type: 'FeatureCollection', features } : EMPTY_DELIVERY;
}

function setGeoJson(
  scene: MapLibreMap | null,
  sourceId: string,
  data: MarkerCollection | DeliveryCollection,
) {
  const source = scene?.getSource<GeoJSONSource>(sourceId);
  if (source) void source.setData(data);
}

const MapTooltips = memo(function MapTooltips({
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
  byId: Map<string, MarkerRecord>;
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
    if (hovered && hovered.kind !== 'van') tips.push(hovered);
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
            <span>{tip.title}</span>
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

// The WebGL scene, interaction handlers and camera survive selection, polls and list changes.
export const RouteMap = memo(function RouteMap({
  fixture,
  houseNumbersVersion,
  addressData,
  loading,
  mode,
  overview,
  partial,
  selectPoint,
  selectedPoint,
  card,
  drivers,
  driver,
  stops,
  stop,
  focusLoc,
  onHoverLoc,
  onToggleLoc,
  hover,
  prepare,
  chooseDriver,
  chooseStop,
  legend,
}: Props) {
  const target = useRef<HTMLDivElement>(null);
  const map = useRef<MapLibreMap | null>(null);
  const sourceRef = useRef<VectorSourceSpecification | null>(null);
  const addition = useMapOverlay(houseNumbersVersion, map);
  const versionRef = useRef({ houseNumbersVersion, addition });
  versionRef.current = { houseNumbersVersion, addition };
  const [overlay] = useState(() => {
    const el = document.createElement('div');
    el.className = 'lr-overlay';
    return el;
  });
  const [failed, setFailed] = useState(false);
  const [retry, setRetry] = useState(0);
  const last = useRef<string>(undefined);
  const fleetCamera = useRef<FleetCamera>(undefined);
  const pendingCamera = useRef<CameraTarget>(undefined);
  const finishFit = useRef(false);

  const fleetDrivers = overview ? undefined : drivers;
  const { markersGeoJson, byId } = useMemo(() => {
    const features: MarkerFeature[] = [];
    const lookup = new Map<string, MarkerRecord>();
    const nextId = nextStop(stops)?.id;
    for (const d of driver ? [driver] : (fleetDrivers ?? [])) {
      if (!valid(d.position)) continue;
      const lngLat: [number, number] = [d.position.longitude, d.position.latitude];
      const kind = driver ? 'van' : 'driver';
      const title = [d.name, d.route, paceLabel(d)].filter(Boolean).join(' · ');
      const palette = PACE_COLORS[pace(d)];
      const feature: MarkerFeature = {
        type: 'Feature',
        geometry: { type: 'Point', coordinates: lngLat },
        properties: {
          id: d.id,
          kind,
          label: initials(d.name),
          color: palette.color,
          textColor: palette.textColor,
          priority: kind === 'van' ? 6 : 1,
        },
      };
      features.push(feature);
      lookup.set(d.id, { id: d.id, kind, lngLat, title, feature });
    }
    for (const s of overview ?? stops) {
      if (!valid(s.position)) continue;
      const lngLat: [number, number] = [s.position.longitude, s.position.latitude];
      const state = 'state' in s ? s.state : stopState(s);
      const point = 'key' in s ? s : undefined;
      const id = point?.key ?? s.id;
      const isNext = !point && s.id === nextId;
      const title = [point?.driver.route, s.number, s.address].filter(Boolean).join(' · ');
      const feature: MarkerFeature = {
        type: 'Feature',
        geometry: { type: 'Point', coordinates: lngLat },
        properties: {
          id,
          dense: (point && mode === 'all') || undefined,
          kind: 'stop',
          label: String(s.number),
          color: STATE_COLORS[state],
          textColor: '#ffffff',
          priority: isNext ? 5 : state === 'issue' ? 4 : state === 'left' ? 3 : 2,
          next: isNext || undefined,
        },
      };
      features.push(feature);
      lookup.set(id, {
        id,
        kind: 'stop',
        lngLat,
        title,
        packages: 'packages' in s ? s.packages.length : undefined,
        stop: 'packages' in s ? s : undefined,
        point,
        feature,
      });
    }
    return {
      markersGeoJson: features.length
        ? ({ type: 'FeatureCollection', features } satisfies MarkerCollection)
        : EMPTY_GEOJSON,
      byId: lookup,
    };
  }, [fleetDrivers, driver, stops, overview, mode]);

  const fitted = useMemo<(LivePoint | null)[]>(
    () =>
      driver
        ? [driver.position, ...stops.map((s) => s.position)]
        : (overview ?? fleetDrivers ?? []).map((d) => d.position),
    [driver, fleetDrivers, stops, overview],
  );

  const locInfo = useMemo(
    () => (stop && stopState(stop) === 'completed' ? stopLocations(stop) : null),
    [stop],
  );
  const groups = useMemo(() => locInfo?.groups ?? [], [locInfo]);
  const multiLocation = locInfo?.multiLocation ?? false;
  const scans = useMemo(() => locInfo?.allScans ?? [], [locInfo]);
  const deliveryGeoJson = useMemo(() => buildDeliveryGeoJson(scans, focusLoc), [scans, focusLoc]);

  const markersRef = useRef(markersGeoJson);
  markersRef.current = markersGeoJson;
  const byIdRef = useRef(byId);
  byIdRef.current = byId;
  const stopRef = useRef(stop);
  stopRef.current = stop;
  const selectedId = stop?.id ?? selectedPoint?.key;
  const stopIdRef = useRef(selectedId);
  stopIdRef.current = selectedId;
  const pointRef = useRef(selectPoint);
  pointRef.current = selectPoint;
  const groupsRef = useRef(groups);
  groupsRef.current = groups;
  const scansRef = useRef(scans);
  scansRef.current = scans;
  const deliveryRef = useRef(deliveryGeoJson);
  deliveryRef.current = deliveryGeoJson;
  const hoverRef = useRef(hover);
  hoverRef.current = hover;
  const chooseDriverRef = useRef(chooseDriver);
  const prepareRef = useRef(prepare);
  prepareRef.current = prepare;
  chooseDriverRef.current = chooseDriver;
  const chooseStopRef = useRef(chooseStop);
  chooseStopRef.current = chooseStop;

  const syncStyle = useRef<() => void>(() => {});
  const syncTipsRef = useRef<() => void>(() => {});
  const syncActiveRef = useRef<() => void>(() => {});

  useLayoutEffect(() => {
    const container = target.current!;
    const initialActive = buildActiveGeoJson(
      byIdRef.current,
      stopIdRef.current,
      hoverRef.current.get(),
    );
    const scene = new MapLibreMap({
      container,
      style: emptyStyle(darkTheme(), markersRef.current, initialActive, deliveryRef.current),
      attributionControl: false,
      dragRotate: false,
      pitchWithRotate: false,
      touchPitch: false,
      renderWorldCopies: false,
      fadeDuration: duration(160),
      minZoom: 1,
      maxZoom: 20,
      maxBounds: fixture ? sampleBounds : undefined,
      center: fixture ? [-116.39, 43.618] : [0, 0],
      zoom: fixture ? 13 : 1,
      transformRequest: transformTileRequest,
    });
    installMarkerIcons(scene);
    scene.touchZoomRotate.disableRotation();
    map.current = scene;
    const canvasContainer = scene.getCanvasContainer();
    canvasContainer.append(overlay);

    let width = container.clientWidth;
    let height = container.clientHeight;
    let dragging = false;
    let mapHovered: string | undefined;

    const syncTips = () => {
      const count = overlay.children.length;
      if (!count) return;
      if (!width || !height) {
        width = container.clientWidth;
        height = container.clientHeight;
        if (!width || !height) return;
      }
      const zoom = scene.getZoom();
      const mapLookup = byIdRef.current;
      const selectedStop = stopRef.current;
      const currentGroups = groupsRef.current;
      const currentScans = scansRef.current;
      const singlePlannedPoint =
        currentGroups.length === 1 && valid(currentGroups[0]!.planned)
          ? currentGroups[0]!.planned
          : selectedStop && valid(selectedStop.position)
            ? selectedStop.position
            : null;
      const plannedPt = singlePlannedPoint
        ? scene.project([singlePlannedPoint.longitude, singlePlannedPoint.latitude])
        : null;
      const firstScanPt = currentScans[0]
        ? scene.project([currentScans[0].point.longitude, currentScans[0].point.latitude])
        : null;
      const stopSize = stopDiameter(zoom);
      for (let i = 0; i < count; i++) {
        const node = overlay.children[i] as HTMLElement;
        const id = node.dataset.marker;
        if (id) {
          const item = mapLookup.get(id);
          if (!item) continue;
          const pixel = scene.project(item.lngLat);
          const size = item.kind === 'stop' ? stopSize : 30;
          positionTip(node, pixel.x, pixel.y, width, height, size);
          continue;
        }
        const loc = node.dataset.loc;
        if (loc === 'planned' && plannedPt) {
          node.style.transform = 'translate3d(' + plannedPt.x + 'px,' + plannedPt.y + 'px,0)';
          node.style.setProperty('--pin-size', stopSize.toFixed(1) + 'px');
          const tipSide = plannedPt.x > 268 ? 'left' : plannedPt.x < width - 268 ? 'right' : '';
          let pos = firstScanPt && firstScanPt.y < plannedPt.y ? 'below' : 'above';
          if (!tipSide) pos = plannedPt.x < 96 ? 'right' : 'left';
          else if (pos === 'above' && plannedPt.y < 52) pos = 'below';
          else if (pos === 'below' && plannedPt.y > height - 48) pos = 'above';
          node.dataset.pos = pos;
          continue;
        }
        if (loc?.startsWith('planned-')) {
          const group = currentGroups[Number(loc.slice(8))];
          if (!group || !valid(group.planned)) continue;
          const pt = scene.project([group.planned.longitude, group.planned.latitude]);
          node.style.transform = 'translate3d(' + pt.x + 'px,' + pt.y + 'px,0)';
          node.style.setProperty('--pin-size', '22px');
          continue;
        }
        if (loc?.startsWith('actual-')) {
          const scan = currentScans[Number(loc.slice(7))];
          if (!scan) continue;
          const scanPt = scene.project([scan.point.longitude, scan.point.latitude]);
          const originPt = valid(scan.planned)
            ? scene.project([scan.planned.longitude, scan.planned.latitude])
            : plannedPt;
          node.style.transform = 'translate3d(' + scanPt.x + 'px,' + scanPt.y + 'px,0)';
          node.style.setProperty('--pin-size', '18px');
          const dx = originPt ? scanPt.x - originPt.x : 0;
          const dy = originPt ? scanPt.y - originPt.y : 1;
          let pos: 'above' | 'below' | 'left' | 'right';
          if (originPt && Math.abs(dx) > Math.abs(dy) * 1.35) {
            pos =
              dx >= 0
                ? scanPt.x < width - 125
                  ? 'right'
                  : 'left'
                : scanPt.x > 125
                  ? 'left'
                  : 'right';
          } else {
            pos = dy < 0 ? 'above' : 'below';
            if (pos === 'below' && scanPt.y > height - 44) pos = 'above';
            else if (pos === 'above' && scanPt.y < 44) pos = 'below';
          }
          node.dataset.pos = pos;
        }
      }
    };

    const syncActive = () => {
      const activeData = buildActiveGeoJson(
        byIdRef.current,
        stopIdRef.current,
        hoverRef.current.get(),
      );
      setGeoJson(scene, ACTIVE_MARKERS_SOURCE, activeData);
    };

    syncTipsRef.current = syncTips;
    syncActiveRef.current = syncActive;

    const hitAt = (point: { x: number; y: number }): MarkerRecord | undefined => {
      const hits = scene.queryRenderedFeatures([point.x, point.y], {
        layers: [...MARKER_HIT_LAYERS],
      });
      for (const hit of hits) {
        const props = hit.properties as Record<string, unknown> | undefined;
        const kind = props?.kind;
        const id = props?.id;
        if (kind === 'van' || typeof id !== 'string') continue;
        const record = byIdRef.current.get(id);
        if (record) return record;
      }
      return undefined;
    };

    const cancelPending = () => {
      pendingCamera.current = undefined;
      finishFit.current = false;
    };
    const onResize = () => {
      width = container.clientWidth;
      height = container.clientHeight;
      syncTips();
    };
    const clearMapHover = () => {
      canvasContainer.style.cursor = '';
      if (mapHovered !== undefined) {
        const prev = mapHovered;
        mapHovered = undefined;
        hoverRef.current.clear(prev);
      }
    };

    canvasContainer.addEventListener('pointerleave', clearMapHover);
    scene.on('dragstart', () => {
      dragging = true;
      clearMapHover();
      hoverRef.current.set(undefined);
      cancelPending();
    });
    scene.on('dragend', () => {
      dragging = false;
    });
    scene.on('wheel', cancelPending);
    scene.on('touchstart', (event) => {
      cancelPending();
      if (event.points.length !== 1) return;
      const record = hitAt(event.point);
      if (record?.kind === 'driver') prepareRef.current(record.id);
    });
    scene.on('mousemove', (e) => {
      if (dragging) return;
      const record = hitAt(e.point);
      const next = record?.id;
      canvasContainer.style.cursor = next ? 'pointer' : '';
      if (next === mapHovered) return;
      const prev = mapHovered;
      mapHovered = next;
      if (next !== undefined) hoverRef.current.set(next);
      else if (prev !== undefined) hoverRef.current.clear(prev);
    });
    scene.on('click', (e) => {
      const record = hitAt(e.point);
      if (!record) return pointRef.current();
      if (record.kind === 'driver') chooseDriverRef.current(record.id);
      else if (record.point) pointRef.current(record.point);
      else if (record.stop) chooseStopRef.current(record.stop);
    });
    scene.on('dblclick', (e) => {
      cancelPending();
      if (hitAt(e.point)) e.preventDefault();
    });
    scene.on('move', syncTips);
    scene.on('moveend', () => {
      pendingCamera.current = undefined;
      syncTips();
    });
    scene.on('resize', onResize);

    const unsubscribeHover = hoverRef.current.subscribe(() => {
      syncActive();
    });

    syncStyle.current = () => {
      const activeData = buildActiveGeoJson(
        byIdRef.current,
        stopIdRef.current,
        hoverRef.current.get(),
      );
      if (sourceRef.current) {
        scene.setStyle(
          streetStyle(
            darkTheme(),
            sourceRef.current,
            markersRef.current,
            activeData,
            deliveryRef.current,
            versionRef.current.houseNumbersVersion,
            versionRef.current.addition,
          ),
          {
            diff: true,
          },
        );
      } else {
        scene.setStyle(
          emptyStyle(darkTheme(), markersRef.current, activeData, deliveryRef.current),
        );
      }
    };
    const observer = new MutationObserver(syncStyle.current);
    observer.observe(document.documentElement, {
      attributes: true,
      attributeFilter: ['data-theme'],
    });

    return () => {
      unsubscribeHover();
      observer.disconnect();
      syncStyle.current = () => {};
      canvasContainer.removeEventListener('pointerleave', clearMapHover);
      overlay.remove();
      scene.remove();
      map.current = null;
      sourceRef.current = null;
      last.current = undefined;
      finishFit.current = false;
      fleetCamera.current = undefined;
      pendingCamera.current = undefined;
      syncTipsRef.current = () => {};
      syncActiveRef.current = () => {};
    };
  }, [fixture, overlay]);

  useEffect(() => {
    const scene = map.current;
    if (!scene) return;
    const controller = new AbortController();
    const onError = (event: { error?: unknown; sourceId?: string }) => {
      if (
        !controller.signal.aborted &&
        event.error &&
        event.sourceId !== HOUSE_NUMBERS &&
        event.sourceId !== OVERLAY_NUMBERS
      )
        setFailed(true);
    };
    scene.on('error', onError);
    void tileSource(fixture, controller.signal)
      .then((source) => {
        if (controller.signal.aborted) return;
        sourceRef.current = source;
        syncStyle.current();
      })
      .catch(() => {
        if (!controller.signal.aborted) setFailed(true);
      });
    return () => {
      controller.abort();
      scene.off('error', onError);
    };
  }, [fixture, retry]);

  // The private catalog can finish before the basemap. A refresh never restarts
  // the street request or resets the driver's zoom and position.
  useEffect(() => {
    if (sourceRef.current) syncStyle.current();
  }, [houseNumbersVersion, addition]);

  // Push GeoJSON markers to GPU only when drivers/stops change (never on hover).
  useLayoutEffect(() => {
    setGeoJson(map.current, MARKERS_SOURCE, markersGeoJson);
    syncActiveRef.current();
  }, [markersGeoJson]);

  // Push delivery scan overlay when the selected stop or its scans change.
  useLayoutEffect(() => {
    setGeoJson(map.current, DELIVERY_SOURCE, deliveryGeoJson);
  }, [deliveryGeoJson]);

  // Update the 0-2 feature highlight ring when selected stop changes, panning only if off-screen.
  // Depend on coordinate values (not object identity) so 60s polls never pan back after user pan.
  const stopLat = (stop ?? selectedPoint)?.position?.latitude;
  const stopLng = (stop ?? selectedPoint)?.position?.longitude;
  const navigation = driver
    ? JSON.stringify([driver.id, driver.assignmentAt, !!stops.length])
    : mode;
  useLayoutEffect(() => {
    syncActiveRef.current();
    const scene = map.current;
    if (scene && last.current === navigation && stopLat != null && stopLng != null) {
      const point: LivePoint = { latitude: stopLat, longitude: stopLng };
      if (valid(point)) {
        const target = reveal(scene, point);
        if (target) pendingCamera.current = target;
      }
    }
  }, [selectedId, stopLat, stopLng, navigation]);

  useLayoutEffect(() => {
    // Fit once per navigation, leaving the dispatcher's camera alone on refresh or stop selection.
    const scene = map.current;
    if (!scene) return;
    const container = scene.getContainer();
    const width = container.clientWidth;
    const height = container.clientHeight;
    if (!width || !height || loading) return;
    if (selectedPoint) finishFit.current = false;
    if (last.current === navigation) {
      if (finishFit.current && !partial) {
        finishFit.current = false;
        pendingCamera.current = focus(scene, fitted, true);
      }
      return;
    }
    // Keep the whole dispatch area in view during a cold fill. Fit to
    // the stops once when complete, unless the dispatcher took control.
    finishFit.current = !!overview && partial && !selectedPoint;
    const hasPoints = fitted.some(valid);
    const saved = fleetCamera.current;
    if (!driver && saved && (drivers.length || overview)) {
      fleetCamera.current = undefined;
      // Mapped stops can arrive before GPS. Returning to the overview must
      // never count as fitting the first driver positions.
      const firstFit = saved.key === 'overview' && hasPoints;
      if (!firstFit && saved.width === width && saved.height === height) {
        pendingCamera.current = moveCamera(scene, saved, 490);
        last.current = saved.key;
        return;
      }
    } else if (!hasPoints && last.current !== undefined) {
      // Keep the current camera through empty polls.
      return;
    }
    if (driver && (last.current === 'overview' || last.current === mode)) {
      // Opening a route cancels any fleet fit in progress. Save its destination
      // before that happens. Manual navigation cancels the fit and clears it.
      const center = scene.getCenter();
      const camera = pendingCamera.current ?? {
        center: [center.lng, center.lat] as [number, number],
        zoom: scene.getZoom(),
      };
      fleetCamera.current = { key: last.current, width, height, ...camera };
    }
    // Include a customer pickup when the dispatcher explicitly opened it
    // from the fleet. Fit map still shows every stop and the van.
    const opening = driver
      ? stops
          .filter((s) => s.id === stop?.id || s.packages.some((p) => p.task !== 'PICK_UP'))
          .map((s) => s.position)
      : finishFit.current
        ? [...drivers.map((d) => d.position), ...fitted]
        : [];
    pendingCamera.current = focus(
      scene,
      opening.some(valid) ? opening : fitted,
      last.current !== undefined,
    );
    last.current = hasPoints ? navigation : 'overview';
  }, [
    drivers,
    driver,
    stops,
    fitted,
    loading,
    mode,
    overview,
    navigation,
    stop?.id,
    partial,
    selectedPoint,
  ]);

  function zoom(by: number) {
    finishFit.current = false;
    const scene = map.current;
    if (!scene) return;
    const targetZoom = Math.max(1, Math.min(20, scene.getZoom() + by));
    const center = scene.getCenter();
    pendingCamera.current = moveCamera(
      scene,
      { center: [center.lng, center.lat], zoom: targetZoom },
      240,
    );
  }

  return (
    <section className="lr-map" aria-label="Route map">
      <div className="lr-map-target" ref={target} tabIndex={0} aria-label="Map" />
      {addressData && houseNumbersVersion && (
        <AddressCard
          key={houseNumbersVersion + String(fixture) + addition?.version}
          addition={addition}
          map={map}
          source={sourceRef}
          version={houseNumbersVersion}
        />
      )}
      <MapTooltips
        hover={hover}
        stop={stop}
        cardKey={selectedPoint?.key}
        groups={groups}
        multiLocation={multiLocation}
        scans={scans}
        focusLoc={focusLoc}
        onHoverLoc={onHoverLoc}
        onToggleLoc={onToggleLoc}
        byId={byId}
        overlay={overlay}
        syncRef={syncTipsRef}
      />
      {card}
      <div className="lr-map-top">
        {driver ? (
          <button type="button" className="lr-back" onClick={() => chooseDriver()}>
            <ArrowLeft size={16} />
            {mode === 'drivers' ? 'All drivers' : modeNames[mode]}
          </button>
        ) : (
          legend
        )}
      </div>
      {failed && (
        <button
          className="lr-retry"
          onClick={() => {
            sourceRef.current = null;
            setFailed(false);
            setRetry((n) => n + 1);
          }}
        >
          Reload map
        </button>
      )}
      <div className="lr-tools">
        <button
          title="Fit map"
          aria-label="Fit map"
          onClick={() => {
            finishFit.current = false;
            if (map.current) pendingCamera.current = focus(map.current, fitted, true);
          }}
        >
          <Scan />
        </button>
        <button title="Zoom in" aria-label="Zoom in" onClick={() => zoom(1)}>
          <Plus />
        </button>
        <button title="Zoom out" aria-label="Zoom out" onClick={() => zoom(-1)}>
          <Minus />
        </button>
      </div>
      <div className="lr-credit">
        {houseNumbersVersion && (
          <>
            <a href="https://docs.overturemaps.org/attribution/" rel="noreferrer" target="_blank">
              © Overture Maps
            </a>{' '}
            ·{' '}
            <a href="https://www.geonames.org/" rel="noreferrer" target="_blank">
              GeoNames
            </a>{' '}
            ·{' '}
          </>
        )}
        <a href="https://openfreemap.org" rel="noreferrer" target="_blank">
          OpenFreeMap
        </a>{' '}
        ·{' '}
        <a href="https://openmaptiles.org" rel="noreferrer" target="_blank">
          © OpenMapTiles
        </a>{' '}
        ·{' '}
        <a href="https://www.openstreetmap.org/copyright" rel="noreferrer" target="_blank">
          © OpenStreetMap
        </a>
      </div>
    </section>
  );
});
