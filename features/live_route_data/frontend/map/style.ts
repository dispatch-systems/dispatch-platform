import { Fill, Stroke, Style, Text } from 'ol/style.js';
import type { StyleFunction } from 'ol/style/Style.js';

// OpenMapTiles layer names. Reuse the same paint for a class at a given zoom.
export function streetStyle(dark: boolean): StyleFunction {
  const fill = (day: string, night: string, z: number) =>
    new Style({ fill: new Fill({ color: dark ? night : day }), zIndex: z });
  const park = fill('#d8eadc', '#17392f', 1);
  const land = fill('#eceff3', '#1b2535', 0);
  const water = fill('#b6d9f7', '#103454', 2);
  const building = fill('#dce2e9', '#303e51', 3);
  const roadColor = dark ? '#435269' : '#ffffff';
  const outline = dark ? '#131e2f' : '#ced5df';
  const lines = new Map<string, Style[]>();
  const border = (color: string, width: number) =>
    new Style({ stroke: new Stroke({ color, width }), zIndex: 6 });
  const countryLine = border(dark ? '#808da2' : '#929fb3', 1.5);
  const stateLine = border(dark ? '#53647c' : '#b8c3d2', 1);
  const highway = border(dark ? '#3c4c63' : '#fff', 1.3);
  const place = (font: string, color: string, zIndex: number) =>
    new Style({
      zIndex,
      text: new Text({
        font: font + ' Inter, sans-serif',
        fill: new Fill({ color }),
        stroke: new Stroke({ color: dark ? '#172333ee' : '#f5f8fcee', width: 3 }),
        padding: [3, 6, 3, 6],
      }),
    });
  const country = place('650 15px', dark ? '#c8d3e4' : '#53647d', 15);
  const state = place('550 11px', dark ? '#8fa3bf' : '#75869e', 13);
  const city = place('550 12px', dark ? '#e0e8f4' : '#394c65', 14);
  const label = new Text({
    placement: 'line',
    overflow: false,
    repeat: 340,
    font: '500 11px Inter, sans-serif',
    fill: new Fill({ color: dark ? '#d1dbe9' : '#516071' }),
    stroke: new Stroke({ color: dark ? '#213045ed' : '#fffffff0', width: 3 }),
  });
  const street = new Style({ text: label, zIndex: 12 });
  const house = new Text({
    font: '10px Inter, sans-serif',
    fill: new Fill({ color: dark ? '#aab6c6' : '#697789' }),
  });
  const number = new Style({ text: house, zIndex: 11 });
  return (feature, resolution) => {
    const layer = String(feature.get('layer')),
      kind = String(feature.get('class'));
    if (layer === 'landcover' || layer === 'landuse')
      return [
        'grass',
        'park',
        'wood',
        'forest',
        'cemetery',
        'pitch',
        'playground',
        'farmland',
      ].includes(kind)
        ? park
        : land;
    if (layer === 'water') return water;
    if (layer === 'boundary' && resolution > 25 && !feature.get('maritime')) {
      if (feature.get('admin_level') === 2) return countryLine;
      if (feature.get('admin_level') === 4) return stateLine;
    }
    if (layer === 'place' && resolution > 19) {
      const rank = Number(feature.get('rank'));
      const name = String(feature.get('name:en') ?? feature.get('name') ?? '');
      if (kind === 'country' && resolution > 3000 && rank <= 2) {
        country.getText()!.setText(name.toUpperCase());
        return country;
      }
      if (kind === 'state' && resolution > 400 && resolution < 9000) {
        state.getText()!.setText(name);
        return state;
      }
      const maxRank = resolution > 10000 ? 2 : resolution > 4000 ? 3 : resolution > 1500 ? 5 : 10;
      if ((kind === 'city' || (kind === 'town' && resolution < 250)) && rank <= maxRank) {
        city.getText()!.setText(name);
        return city;
      }
    }
    if (layer === 'building' && resolution < 3.5) return building;
    if (layer === 'housenumber' && resolution < 0.48) {
      house.setText(String(feature.get('housenumber') ?? ''));
      return number;
    }
    if (layer === 'transportation_name' && resolution < 19 && feature.get('name')) {
      label.setText(String(feature.get('name')));
      return street;
    }
    if (layer !== 'transportation') return;
    if (resolution > 150) {
      if (resolution < 3000 && (kind === 'motorway' || kind === 'trunk')) return highway;
      return;
    }
    const major = ['motorway', 'trunk', 'primary', 'secondary', 'tertiary'].includes(kind);
    const minor = ['minor', 'residential', 'unclassified'].includes(kind);
    if (!major && !minor && !(kind === 'service' && resolution < 3)) return;
    const width = Math.min(
      42,
      Math.max(major ? 4 : minor ? 2 : 1, Math.round((major ? 15 : minor ? 8 : 4) / resolution)),
    );
    const z = major ? 8 : minor ? 6 : 4;
    const key = z + '-' + width;
    let styles = lines.get(key);
    if (!styles) {
      const edge = (color: string, w: number, zIndex: number) =>
        new Style({ stroke: new Stroke({ color, width: w }), zIndex });
      styles = [
        edge(outline, width + 1.7, z),
        edge(major ? (dark ? '#5b6b80' : '#fff9eb') : roadColor, width, z + 1),
      ];
      lines.set(key, styles);
    }
    return styles;
  };
}
