import type { ExpressionSpecification, FilterSpecification, LayerSpecification } from 'maplibre-gl';

const HIGHWAYS = ['motorway', 'trunk'];
const ARTERIALS = ['primary', 'secondary', 'tertiary'];
const MINOR = ['minor', 'residential', 'unclassified'];

const classes = (roads: string[]): ExpressionSpecification => [
  'in',
  ['get', 'class'],
  ['literal', roads],
];

type Width = [zoom: number, road: number, casing: number];

function road(
  source: string,
  id: string,
  filter: FilterSpecification,
  color: string | ExpressionSpecification,
  outline: string,
  widths: [Width, ...Width[]],
): LayerSpecification[] {
  const layer = {
    type: 'line',
    source,
    'source-layer': 'transportation',
    minzoom: widths[0][0],
    filter,
    layout: { 'line-cap': 'round', 'line-join': 'round' },
  } as const;
  const width = (column: 1 | 2): ExpressionSpecification => [
    'interpolate',
    ['exponential', 2],
    ['zoom'],
    ...widths.flatMap((stop) => [stop[0], stop[column]]),
  ];
  return [
    { ...layer, id: id + '-casing', paint: { 'line-color': outline, 'line-width': width(2) } },
    { ...layer, id, paint: { 'line-color': color, 'line-width': width(1) } },
  ];
}

export function roadLayers(
  source: string,
  theme: 'light' | 'dark' | 'slate',
): LayerSpecification[] {
  const slate = theme === 'slate';
  const light = theme === 'light';
  const outline = slate ? '#17222f' : light ? '#ced5df' : '#131e2f';
  // Let the neighborhood grid recede at fleet scale, then bring it back above the buildings.
  const local: string | ExpressionSpecification = slate
    ? ['interpolate', ['linear'], ['zoom'], 12, '#364352', 15, '#536479']
    : light
      ? '#ffffff'
      : '#435269';
  const layers: LayerSpecification[] = [
    {
      id: 'highway-overview',
      type: 'line',
      source,
      'source-layer': 'transportation',
      minzoom: 4.7,
      maxzoom: 9,
      filter: classes(HIGHWAYS),
      paint: {
        'line-color': slate
          ? ['interpolate', ['linear'], ['zoom'], 5, '#364352', 9, '#83a7c7']
          : light
            ? '#ffffff'
            : '#3c4c63',
        'line-width': 1.3,
      },
    },
    ...road(source, 'road-service', ['==', ['get', 'class'], 'service'], local, outline, [
      [14.6, 1.5, 3.2],
      [17, 5.8, 7.5],
      [20, 24, 26],
    ]),
    ...road(source, 'road-minor', classes(MINOR), local, outline, [
      slate ? [9, 0.4, 0.4] : [9, 2, 3.5],
      slate ? [13, 1.45, 1.9] : [13, 2.6, 4.2],
      [15, 5.5, 7.2],
      [17, 16.2, 18],
      [19.5, 42, 44],
    ]),
  ];
  const major: Width[] = [
    [15, 9.5, 11.2],
    [17, 25, 27],
    [19, 42, 44],
  ];
  if (slate) {
    layers.push(
      ...road(source, 'road-major', classes(ARTERIALS), '#56667a', outline, [
        [9, 1, 1.4],
        [13, 2.9, 3.8],
        ...major,
      ]),
      ...road(source, 'road-highway', classes(HIGHWAYS), '#83a7c7', outline, [
        [9, 1.5, 2.3],
        [13, 5, 6.8],
        ...major,
      ]),
    );
  } else {
    layers.push(
      ...road(
        source,
        'road-major',
        classes([...HIGHWAYS, ...ARTERIALS]),
        light ? '#fff9eb' : '#5b6b80',
        outline,
        [[9, 4, 5.7], [13, 5.1, 6.8], ...major],
      ),
    );
  }
  return layers;
}

export const HIGHWAY_SHIELD = 'highway-shield';

export function highwayNumbers(source: string): LayerSpecification {
  const ref: ExpressionSpecification = [
    'to-string',
    ['coalesce', ['get', 'route_1_ref'], ['get', 'ref'], ''],
  ];
  return {
    id: 'highway-number',
    type: 'symbol',
    source,
    'source-layer': 'transportation_name',
    minzoom: 9,
    maxzoom: 16,
    filter: [
      'all',
      classes(HIGHWAYS),
      ['==', ['geometry-type'], 'LineString'],
      ['!=', ['get', 'ramp'], 1],
      ['>', ['length', ref], 0],
      ['<=', ['length', ref], 5],
    ],
    layout: {
      'symbol-placement': 'line',
      'symbol-spacing': 460,
      'icon-image': HIGHWAY_SHIELD,
      'icon-text-fit': 'both',
      'icon-text-fit-padding': [4, 6, 4, 6],
      'icon-rotation-alignment': 'viewport',
      'text-field': ref,
      'text-font': ['Inter'],
      'text-size': 12,
      'text-rotation-alignment': 'viewport',
      'text-padding': 12,
    },
    paint: { 'text-color': '#f6f8fc' },
  };
}

export const slateStreetNames: FilterSpecification = [
  'all',
  ['has', 'name'],
  [
    'any',
    ['>=', ['zoom'], 14],
    classes(ARTERIALS),
    ['all', classes(HIGHWAYS), ['!', ['has', 'ref']]],
  ],
];
