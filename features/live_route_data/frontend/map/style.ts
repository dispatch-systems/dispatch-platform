import type {
  FilterSpecification,
  LayerSpecification,
  StyleSpecification,
  VectorSourceSpecification,
} from 'maplibre-gl';
import { interFontUrl } from './tiles.js';

const SOURCE = 'streets';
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
const MAJOR_ROADS = ['motorway', 'trunk', 'primary', 'secondary', 'tertiary'];
const MINOR_ROADS = ['minor', 'residential', 'unclassified'];

const parkFilter: FilterSpecification = ['in', ['get', 'class'], ['literal', PARK_CLASSES]];
const nonParkFilter: FilterSpecification = ['!', parkFilter];

export function emptyStyle(dark: boolean): StyleSpecification {
  return {
    version: 8,
    sources: {},
    layers: [
      {
        id: 'background',
        type: 'background',
        paint: { 'background-color': dark ? '#1e2b3c' : '#eef2f6' },
      },
    ],
  };
}

export function streetStyle(dark: boolean, source: VectorSourceSpecification): StyleSpecification {
  const bg = dark ? '#1e2b3c' : '#eef2f6';
  const land = dark ? '#1b2535' : '#eceff3';
  const park = dark ? '#17392f' : '#d8eadc';
  const water = dark ? '#103454' : '#b6d9f7';
  const building = dark ? '#303e51' : '#dce2e9';
  const roadColor = dark ? '#435269' : '#ffffff';
  const majorColor = dark ? '#5b6b80' : '#fff9eb';
  const outline = dark ? '#131e2f' : '#ced5df';
  const placeHalo = dark ? '#172333ee' : '#f5f8fcee';
  const streetHalo = dark ? '#213045ed' : '#fffffff0';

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
    {
      id: 'highway-overview',
      type: 'line',
      source: SOURCE,
      'source-layer': 'transportation',
      minzoom: 4.7,
      maxzoom: 9,
      filter: ['in', ['get', 'class'], ['literal', ['motorway', 'trunk']]],
      paint: { 'line-color': dark ? '#3c4c63' : '#ffffff', 'line-width': 1.3 },
    },
    {
      id: 'road-service-casing',
      type: 'line',
      source: SOURCE,
      'source-layer': 'transportation',
      minzoom: 14.6,
      filter: ['==', ['get', 'class'], 'service'],
      layout: { 'line-cap': 'round', 'line-join': 'round' },
      paint: {
        'line-color': outline,
        'line-width': ['interpolate', ['exponential', 2], ['zoom'], 14.6, 3.2, 17, 7.5, 20, 26],
      },
    },
    {
      id: 'road-service',
      type: 'line',
      source: SOURCE,
      'source-layer': 'transportation',
      minzoom: 14.6,
      filter: ['==', ['get', 'class'], 'service'],
      layout: { 'line-cap': 'round', 'line-join': 'round' },
      paint: {
        'line-color': roadColor,
        'line-width': ['interpolate', ['exponential', 2], ['zoom'], 14.6, 1.5, 17, 5.8, 20, 24],
      },
    },
    {
      id: 'road-minor-casing',
      type: 'line',
      source: SOURCE,
      'source-layer': 'transportation',
      minzoom: 9,
      filter: ['in', ['get', 'class'], ['literal', MINOR_ROADS]],
      layout: { 'line-cap': 'round', 'line-join': 'round' },
      paint: {
        'line-color': outline,
        'line-width': [
          'interpolate',
          ['exponential', 2],
          ['zoom'],
          9,
          3.5,
          13,
          4.2,
          15,
          7.2,
          17,
          18,
          19.5,
          44,
        ],
      },
    },
    {
      id: 'road-minor',
      type: 'line',
      source: SOURCE,
      'source-layer': 'transportation',
      minzoom: 9,
      filter: ['in', ['get', 'class'], ['literal', MINOR_ROADS]],
      layout: { 'line-cap': 'round', 'line-join': 'round' },
      paint: {
        'line-color': roadColor,
        'line-width': [
          'interpolate',
          ['exponential', 2],
          ['zoom'],
          9,
          2,
          13,
          2.6,
          15,
          5.5,
          17,
          16.2,
          19.5,
          42,
        ],
      },
    },
    {
      id: 'road-major-casing',
      type: 'line',
      source: SOURCE,
      'source-layer': 'transportation',
      minzoom: 9,
      filter: ['in', ['get', 'class'], ['literal', MAJOR_ROADS]],
      layout: { 'line-cap': 'round', 'line-join': 'round' },
      paint: {
        'line-color': outline,
        'line-width': [
          'interpolate',
          ['exponential', 2],
          ['zoom'],
          9,
          5.7,
          13,
          6.8,
          15,
          11.2,
          17,
          27,
          19,
          44,
        ],
      },
    },
    {
      id: 'road-major',
      type: 'line',
      source: SOURCE,
      'source-layer': 'transportation',
      minzoom: 9,
      filter: ['in', ['get', 'class'], ['literal', MAJOR_ROADS]],
      layout: { 'line-cap': 'round', 'line-join': 'round' },
      paint: {
        'line-color': majorColor,
        'line-width': [
          'interpolate',
          ['exponential', 2],
          ['zoom'],
          9,
          4,
          13,
          5.1,
          15,
          9.5,
          17,
          25,
          19,
          42,
        ],
      },
    },
    {
      id: 'housenumber',
      type: 'symbol',
      source: SOURCE,
      'source-layer': 'housenumber',
      minzoom: 17.3,
      filter: ['has', 'housenumber'],
      layout: {
        'text-field': ['to-string', ['get', 'housenumber']],
        'text-font': ['Inter'],
        'text-size': 10,
      },
      paint: { 'text-color': dark ? '#aab6c6' : '#697789' },
    },
    {
      id: 'street-label',
      type: 'symbol',
      source: SOURCE,
      'source-layer': 'transportation_name',
      minzoom: 12,
      filter: ['has', 'name'],
      layout: {
        'symbol-placement': 'line',
        'symbol-spacing': 340,
        'text-field': ['to-string', ['get', 'name']],
        'text-font': ['Inter'],
        'text-size': 11,
        'text-max-angle': 30,
      },
      paint: {
        'text-color': dark ? '#d1dbe9' : '#516071',
        'text-halo-color': streetHalo,
        'text-halo-width': 1.5,
      },
    },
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
      maxzoom: 12,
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
          ['step', ['zoom'], 2, 3, 3, 4.3, 5, 5.7, 10],
        ],
      ],
      layout: {
        'text-field': ['coalesce', ['get', 'name:en'], ['get', 'name'], ''],
        'text-font': ['Inter'],
        'text-size': 12,
        'text-padding': 4,
      },
      paint: {
        'text-color': dark ? '#e0e8f4' : '#394c65',
        'text-halo-color': placeHalo,
        'text-halo-width': 1.5,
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
  ];

  return {
    version: 8,
    'font-faces': { Inter: interFontUrl() },
    sources: { [SOURCE]: source },
    layers,
  };
}
