import type {
  ExpressionSpecification,
  FilterSpecification,
  LayerSpecification,
  StyleSpecification,
  VectorSourceSpecification,
} from 'maplibre-gl';
import type { MapOverlay } from '../../api/index.js';
import { highwayNumbers, roadLayers, slateStreetNames } from './roads.js';
import { interFontUrl, matchesEdition, overlaySource } from './tiles.js';

const SOURCE = 'streets';
export const OVERLAY_NUMBERS = 'dispatch-numbers';
export const HOUSE_NUMBERS = 'house-numbers';
export const MARKERS_SOURCE = 'markers';
export const ACTIVE_MARKERS_SOURCE = 'markers-active';
export const DELIVERY_SOURCE = 'delivery-locations';

export const MARKER_HIT_LAYERS = [
  'markers-active-circle',
  'markers-van-circle',
  'markers-next-circle',
  'markers-b3-circle',
  'markers-b2-circle',
  'markers-b1-circle',
  'markers-dots',
] as const;

export type MarkerFeature = {
  type: 'Feature';
  geometry: { type: 'Point'; coordinates: [number, number] };
  properties: {
    id: string;
    kind: 'driver' | 'van' | 'stop';
    label: string;
    color: string;
    textColor: string;
    priority: number;
    next?: boolean;
    stale?: boolean;
    dense?: boolean;
  };
};

export type MarkerCollection = {
  type: 'FeatureCollection';
  features: MarkerFeature[];
};

export const EMPTY_GEOJSON: MarkerCollection = {
  type: 'FeatureCollection',
  features: [],
};

export type DeliveryFeature =
  | {
      type: 'Feature';
      geometry: { type: 'LineString'; coordinates: [[number, number], [number, number]] };
      properties: { color: string; opacity: number };
    }
  | {
      type: 'Feature';
      geometry: { type: 'Point'; coordinates: [number, number] };
      properties: { color: string; opacity: number };
    };

export type DeliveryCollection = {
  type: 'FeatureCollection';
  features: DeliveryFeature[];
};

export const EMPTY_DELIVERY: DeliveryCollection = {
  type: 'FeatureCollection',
  features: [],
};

const PARK_CLASSES = [
  'grass',
  'park',
  'wood',
  'forest',
  'cemetery',
  'pitch',
  'playground',
  'farmland',
];

const parkFilter: FilterSpecification = ['in', ['get', 'class'], ['literal', PARK_CLASSES]];
const nonParkFilter: FilterSpecification = ['!', parkFilter];

// The icon's colored disc has a radius of 15 CSS pixels at full size.
function dotRadius(unit = 1): ExpressionSpecification {
  const radius = (stop: number): ExpressionSpecification => [
    'case',
    ['==', ['get', 'kind'], 'stop'],
    ['case', ['==', ['get', 'next'], true], (stop + 1.5) / unit, stop / unit],
    15 / unit,
  ];
  return [
    'interpolate',
    ['linear'],
    ['zoom'],
    12.5,
    radius(8.5),
    14.5,
    radius(10.5),
    16.5,
    radius(12.5),
    18,
    radius(13.5),
  ];
}

const ringRadius: ExpressionSpecification = [
  'interpolate',
  ['linear'],
  ['zoom'],
  12.5,
  [
    'case',
    ['==', ['get', 'kind'], 'stop'],
    ['case', ['==', ['get', 'next'], true], 12.5, 10.5],
    17,
  ],
  14.5,
  [
    'case',
    ['==', ['get', 'kind'], 'stop'],
    ['case', ['==', ['get', 'next'], true], 14.5, 12.5],
    17,
  ],
  16.5,
  [
    'case',
    ['==', ['get', 'kind'], 'stop'],
    ['case', ['==', ['get', 'next'], true], 16.5, 14.5],
    17,
  ],
  18,
  [
    'case',
    ['==', ['get', 'kind'], 'stop'],
    ['case', ['==', ['get', 'next'], true], 17.5, 15.5],
    17,
  ],
];

const nextHaloRadius: ExpressionSpecification = [
  'interpolate',
  ['linear'],
  ['zoom'],
  12.5,
  16.5,
  14.5,
  19,
  16.5,
  21.5,
  18,
  23,
];

const nextRingRadius: ExpressionSpecification = [
  'interpolate',
  ['linear'],
  ['zoom'],
  12.5,
  12.5,
  14.5,
  15,
  16.5,
  17,
  18,
  18,
];

function markerBand(
  prefix: string,
  source: string,
  dark: boolean,
  filter?: ExpressionSpecification,
  highlighted = false,
): LayerSpecification[] {
  const card = dark ? '#171c26' : '#ffffff';
  const foreground = dark ? '#edf1f7' : '#171b25';
  const visible: FilterSpecification | undefined = filter && [
    'all',
    filter,
    ['any', ['!=', ['get', 'dense'], true], ['>=', ['zoom'], 15]],
  ];
  const base = visible ? { filter: visible } : {};
  const layers: LayerSpecification[] = [
    {
      id: `${prefix}-shadow`,
      type: 'circle',
      source,
      ...base,
      paint: {
        'circle-radius': dotRadius(),
        'circle-color': '#10182745',
        'circle-blur': 0.45,
        'circle-translate': [0, 1.5],
        'circle-pitch-alignment': 'viewport',
      },
    },
  ];
  if (highlighted) {
    layers.push({
      id: `${prefix}-ring`,
      type: 'circle',
      source,
      ...base,
      paint: {
        'circle-radius': ringRadius,
        'circle-color': 'rgba(0, 0, 0, 0)',
        'circle-stroke-color': foreground,
        'circle-stroke-width': 2.2,
        'circle-pitch-alignment': 'viewport',
      },
    });
  } else if (prefix === 'markers-next') {
    layers.push(
      {
        id: `${prefix}-halo`,
        type: 'circle',
        source,
        ...base,
        paint: {
          'circle-radius': nextHaloRadius,
          'circle-color': '#2563eb',
          'circle-opacity': dark ? 0.28 : 0.22,
          'circle-pitch-alignment': 'viewport',
        },
      },
      {
        id: `${prefix}-ring`,
        type: 'circle',
        source,
        ...base,
        paint: {
          'circle-radius': nextRingRadius,
          'circle-color': 'rgba(0, 0, 0, 0)',
          'circle-stroke-color': dark ? '#93c5fd' : '#2563eb',
          'circle-stroke-width': 2,
          'circle-stroke-opacity': 0.92,
          'circle-pitch-alignment': 'viewport',
        },
      },
    );
  } else if (prefix === 'markers-van') {
    layers.push({
      id: `${prefix}-ring`,
      type: 'circle',
      source,
      ...base,
      paint: {
        'circle-radius': 17,
        'circle-color': 'rgba(0, 0, 0, 0)',
        'circle-stroke-color': foreground,
        'circle-stroke-width': 2.2,
        'circle-pitch-alignment': 'viewport',
      },
    });
  }
  // A single symbol keeps the top bubble opaque over every part of lower labels.
  layers.push({
    id: `${prefix}-circle`,
    type: 'symbol',
    source,
    ...base,
    layout: {
      'icon-image': [
        'concat',
        ['case', ['==', ['get', 'stale'], true], 'last:', 'route:'],
        `${card}:`,
        ['get', 'color'],
        ':',
        ['get', 'textColor'],
        ':',
        ['get', 'label'],
      ],
      'icon-size': dotRadius(15),
      'icon-allow-overlap': true,
      'icon-ignore-placement': true,
      'icon-padding': 0,
      'symbol-z-order': 'source',
    },
  });
  return layers;
}

function deliveryLineLayers(dark: boolean): LayerSpecification[] {
  return [
    {
      id: 'delivery-line-casing',
      type: 'line',
      source: DELIVERY_SOURCE,
      filter: ['==', ['geometry-type'], 'LineString'],
      layout: { 'line-cap': 'round' },
      paint: {
        'line-color': dark ? '#0f172a' : '#ffffff',
        'line-width': 4.5,
        'line-opacity': ['*', ['get', 'opacity'], 0.85],
      },
    },
    {
      id: 'delivery-line',
      type: 'line',
      source: DELIVERY_SOURCE,
      filter: ['==', ['geometry-type'], 'LineString'],
      layout: { 'line-cap': 'round' },
      paint: {
        'line-color': ['get', 'color'],
        'line-width': 2.2,
        'line-dasharray': [2.4, 2],
        'line-opacity': ['get', 'opacity'],
      },
    },
  ];
}

function deliveryPointLayers(dark: boolean): LayerSpecification[] {
  const card = dark ? '#171c26' : '#ffffff';
  return [
    {
      id: 'delivery-actual-dot',
      type: 'circle',
      source: DELIVERY_SOURCE,
      filter: ['==', ['geometry-type'], 'Point'],
      paint: {
        'circle-radius': 8.5,
        'circle-color': ['get', 'color'],
        'circle-opacity': ['get', 'opacity'],
        'circle-stroke-color': card,
        'circle-stroke-width': 2.2,
        'circle-stroke-opacity': ['get', 'opacity'],
        'circle-pitch-alignment': 'viewport',
      },
    },
    {
      id: 'delivery-actual-core',
      type: 'circle',
      source: DELIVERY_SOURCE,
      filter: ['==', ['geometry-type'], 'Point'],
      paint: {
        'circle-radius': 3,
        'circle-color': '#ffffff',
        'circle-opacity': ['get', 'opacity'],
        'circle-pitch-alignment': 'viewport',
      },
    },
  ];
}

function markerLayers(dark: boolean): LayerSpecification[] {
  return [
    {
      id: 'markers-dots',
      type: 'circle',
      source: MARKERS_SOURCE,
      maxzoom: 15,
      filter: ['==', ['get', 'dense'], true],
      layout: { 'circle-sort-key': ['get', 'priority'] },
      paint: {
        'circle-radius': ['interpolate', ['linear'], ['zoom'], 10, 2, 14, 4, 15, 7],
        'circle-color': ['get', 'color'],
        'circle-stroke-color': dark ? '#171c26' : '#ffffff',
        'circle-stroke-width': 0.8,
      },
    },
    ...markerBand('markers-b1', MARKERS_SOURCE, dark, ['<=', ['get', 'priority'], 2]),
    ...markerBand('markers-b2', MARKERS_SOURCE, dark, ['==', ['get', 'priority'], 3]),
    ...markerBand('markers-b3', MARKERS_SOURCE, dark, ['==', ['get', 'priority'], 4]),
    ...markerBand('markers-next', MARKERS_SOURCE, dark, ['==', ['get', 'priority'], 5]),
    ...markerBand('markers-van', MARKERS_SOURCE, dark, ['>=', ['get', 'priority'], 6]),
    ...deliveryLineLayers(dark),
    ...markerBand('markers-active', ACTIVE_MARKERS_SOURCE, dark, undefined, true),
    ...deliveryPointLayers(dark),
  ];
}

const palettes = {
  light: {
    bg: '#eef2f6',
    land: '#eceff3',
    park: '#d8eadc',
    water: '#b6d9f7',
    building: '#dce2e9',
    city: '#394c65',
    placeHalo: '#f5f8fcee',
    street: '#516071',
    streetHalo: '#fffffff0',
  },
  dark: {
    bg: '#1e2b3c',
    land: '#1b2535',
    park: '#17392f',
    water: '#103454',
    building: '#303e51',
    city: '#e0e8f4',
    placeHalo: '#172333ee',
    street: '#d1dbe9',
    streetHalo: '#213045ed',
  },
  slate: {
    bg: '#202933',
    land: '#262f3b',
    park: '#223633',
    water: '#0b1e30',
    building: '#344153',
    city: '#f3f7ff',
    placeHalo: '#202936',
    street: '#c3cedb',
    streetHalo: '#202936',
  },
};

export function emptyStyle(
  dark: boolean,
  markers: MarkerCollection = EMPTY_GEOJSON,
  active: MarkerCollection = EMPTY_GEOJSON,
  delivery: DeliveryCollection = EMPTY_DELIVERY,
): StyleSpecification {
  return {
    version: 8,
    'font-faces': { Inter: interFontUrl() },
    sources: {
      [MARKERS_SOURCE]: { type: 'geojson', promoteId: 'id', data: markers },
      [ACTIVE_MARKERS_SOURCE]: { type: 'geojson', data: active },
      [DELIVERY_SOURCE]: { type: 'geojson', data: delivery },
    },
    layers: [
      {
        id: 'background',
        type: 'background',
        paint: { 'background-color': dark ? palettes.slate.bg : palettes.light.bg },
      },
      ...markerLayers(dark),
    ],
  };
}

function numberLabels(source: string, dark: boolean): LayerSpecification {
  return {
    id: source === SOURCE ? 'housenumber' : source,
    type: 'symbol',
    source,
    'source-layer': 'housenumber',
    minzoom: 17.3,
    filter: ['has', 'housenumber'],
    layout: {
      'text-field': ['to-string', ['get', 'housenumber']],
      'text-font': ['Inter'],
      'text-size': ['interpolate', ['linear'], ['zoom'], 17.3, 10, 19, 12],
      'text-padding': 4,
    },
    paint: {
      'text-color': dark ? '#cfdae8' : '#47586e',
      'text-halo-color': dark ? '#263449' : '#eef2f6',
      'text-halo-width': 1,
    },
  };
}

export function streetStyle(
  theme: keyof typeof palettes,
  source: VectorSourceSpecification,
  markers: MarkerCollection = EMPTY_GEOJSON,
  active: MarkerCollection = EMPTY_GEOJSON,
  delivery: DeliveryCollection = EMPTY_DELIVERY,
  houseNumbersVersion: string | null = null,
  addition: MapOverlay | null = null,
): StyleSpecification {
  const supplement =
    addition && matchesEdition(addition, source.tiles?.[0] ?? '') ? addition : null;
  const dark = theme !== 'light';
  const slate = theme === 'slate';
  const { bg, land, park, water, building, city, placeHalo, street, streetHalo } = palettes[theme];

  const layers: LayerSpecification[] = [
    { id: 'background', type: 'background', paint: { 'background-color': bg } },
    {
      id: 'landcover-land',
      type: 'fill',
      source: SOURCE,
      'source-layer': 'landcover',
      filter: nonParkFilter,
      paint: { 'fill-color': land },
    },
    {
      id: 'landuse-land',
      type: 'fill',
      source: SOURCE,
      'source-layer': 'landuse',
      filter: nonParkFilter,
      paint: { 'fill-color': land },
    },
    {
      id: 'landcover-park',
      type: 'fill',
      source: SOURCE,
      'source-layer': 'landcover',
      filter: parkFilter,
      paint: { 'fill-color': park },
    },
    {
      id: 'landuse-park',
      type: 'fill',
      source: SOURCE,
      'source-layer': 'landuse',
      filter: parkFilter,
      paint: { 'fill-color': park },
    },
    {
      id: 'water',
      type: 'fill',
      source: SOURCE,
      'source-layer': 'water',
      paint: { 'fill-color': water },
    },
    {
      id: 'building',
      type: 'fill',
      source: SOURCE,
      'source-layer': 'building',
      minzoom: 14.4,
      paint: { 'fill-color': building },
    },
    ...(houseNumbersVersion
      ? [
          {
            id: 'missing-buildings',
            type: 'fill' as const,
            source: HOUSE_NUMBERS,
            'source-layer': 'footprint',
            minzoom: 17.3,
            paint: { 'fill-color': building },
          },
        ]
      : []),
    {
      id: 'boundary-state',
      type: 'line',
      source: SOURCE,
      'source-layer': 'boundary',
      maxzoom: 11.6,
      filter: ['all', ['==', ['get', 'admin_level'], 4], ['!=', ['get', 'maritime'], 1]],
      paint: { 'line-color': dark ? '#53647c' : '#b8c3d2', 'line-width': 1 },
    },
    {
      id: 'boundary-country',
      type: 'line',
      source: SOURCE,
      'source-layer': 'boundary',
      maxzoom: 11.6,
      filter: ['all', ['==', ['get', 'admin_level'], 2], ['!=', ['get', 'maritime'], 1]],
      paint: { 'line-color': dark ? '#808da2' : '#929fb3', 'line-width': 1.5 },
    },
    ...roadLayers(SOURCE, theme),
    // Existing basemap numbers win label collisions. Streets and route markers stay on top.
    ...(supplement ? [numberLabels(OVERLAY_NUMBERS, dark)] : []),
    ...(houseNumbersVersion ? [numberLabels(HOUSE_NUMBERS, dark)] : []),
    numberLabels(SOURCE, dark),
    {
      id: 'street-label',
      type: 'symbol',
      source: SOURCE,
      'source-layer': 'transportation_name',
      minzoom: 12,
      filter: slate ? slateStreetNames : ['has', 'name'],
      layout: {
        'symbol-placement': 'line',
        'symbol-spacing': slate ? 480 : 340,
        'text-field': ['to-string', ['get', 'name']],
        'text-font': ['Inter'],
        'text-size': slate ? ['interpolate', ['linear'], ['zoom'], 12, 12, 16, 13] : 11,
        'text-max-angle': 30,
      },
      paint: {
        'text-color': street,
        'text-halo-color': streetHalo,
        'text-halo-width': 1.5,
      },
    },
    ...(slate ? [highwayNumbers(SOURCE)] : []),
    {
      id: 'place-state',
      type: 'symbol',
      source: SOURCE,
      'source-layer': 'place',
      minzoom: 3.1,
      maxzoom: 7.6,
      filter: ['==', ['get', 'class'], 'state'],
      layout: {
        'text-field': ['coalesce', ['get', 'name:en'], ['get', 'name'], ''],
        'text-font': ['Inter'],
        'text-size': 11,
        'text-padding': 4,
      },
      paint: {
        'text-color': dark ? '#8fa3bf' : '#75869e',
        'text-halo-color': placeHalo,
        'text-halo-width': 1.5,
      },
    },
    {
      id: 'place-city',
      type: 'symbol',
      source: SOURCE,
      'source-layer': 'place',
      maxzoom: slate ? 14 : 12,
      filter: [
        'all',
        [
          'any',
          ['==', ['get', 'class'], 'city'],
          ['all', ['==', ['get', 'class'], 'town'], ['>=', ['zoom'], 8.3]],
        ],
        [
          '<=',
          ['coalesce', ['to-number', ['get', 'rank']], 99],
          slate
            ? ['step', ['zoom'], 2, 3, 3, 4.3, 5, 5.7, 10, 9, 16, 11, 99]
            : ['step', ['zoom'], 2, 3, 3, 4.3, 5, 5.7, 10],
        ],
      ],
      layout: {
        'text-field': ['coalesce', ['get', 'name:en'], ['get', 'name'], ''],
        'text-font': ['Inter'],
        'text-size': slate ? ['interpolate', ['linear'], ['zoom'], 8, 12, 12, 19] : 12,
        'text-padding': slate ? 8 : 4,
      },
      paint: {
        'text-color': city,
        'text-halo-color': placeHalo,
        'text-halo-width': slate ? 2 : 1.5,
      },
    },
    {
      id: 'place-country',
      type: 'symbol',
      source: SOURCE,
      'source-layer': 'place',
      maxzoom: 4.7,
      filter: [
        'all',
        ['==', ['get', 'class'], 'country'],
        ['<=', ['coalesce', ['to-number', ['get', 'rank']], 99], 2],
      ],
      layout: {
        'text-field': ['coalesce', ['get', 'name:en'], ['get', 'name'], ''],
        'text-transform': 'uppercase',
        'text-font': ['Inter'],
        'text-size': 15,
        'text-padding': 4,
      },
      paint: {
        'text-color': dark ? '#c8d3e4' : '#53647d',
        'text-halo-color': placeHalo,
        'text-halo-width': 1.5,
      },
    },
    ...markerLayers(dark),
  ];

  return {
    version: 8,
    'font-faces': { Inter: interFontUrl() },
    sources: {
      [SOURCE]: source,
      ...(supplement && { [OVERLAY_NUMBERS]: overlaySource(supplement) }),
      ...(houseNumbersVersion && {
        [HOUSE_NUMBERS]: {
          type: 'vector' as const,
          tiles: [`house-numbers://${houseNumbersVersion}/{z}/{x}/{y}.mvt`],
          minzoom: 16,
          maxzoom: 16,
        },
      }),
      [MARKERS_SOURCE]: { type: 'geojson', promoteId: 'id', data: markers },
      [ACTIVE_MARKERS_SOURCE]: { type: 'geojson', data: active },
      [DELIVERY_SOURCE]: { type: 'geojson', data: delivery },
    },
    layers,
  };
}
