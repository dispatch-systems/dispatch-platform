import assert from 'node:assert/strict';
import test from 'node:test';
import { PbfWriter } from 'pbf';
import { buildings, streetTile } from '../../frontend/map/address.js';

// The same position in the source building tile, the private address layer
// and the public label layer has three different scales.
type Fields = Record<string, string | boolean>;
type Feature = { geometry: number[]; fields?: Fields };
function tile(name: string, features: Feature[]) {
  const output = new PbfWriter();
  output.writeMessage(
    3,
    (_, layer) => {
      layer.writeStringField(1, name);
      layer.writeVarintField(15, 2);
      let index = 0;
      for (const { geometry, fields } of features) {
        const tags: number[] = [];
        for (const [key, value] of Object.entries(fields ?? {})) {
          layer.writeStringField(3, key);
          layer.writeMessage(
            4,
            (_, data) => {
              if (typeof value === 'boolean') data.writeBooleanField(7, value);
              else data.writeStringField(1, value);
            },
            null,
          );
          tags.push(index, index++);
        }
        layer.writeMessage(
          2,
          (_, feature) => {
            feature.writePackedVarint(2, tags);
            feature.writeVarintField(3, name === 'building' ? 3 : 1);
            feature.writePackedVarint(4, geometry);
          },
          null,
        );
      }
    },
    null,
  );
  return { x: 0, y: 0, data: new Uint8Array(output.finish()).buffer };
}
const roof = { geometry: [9, 200, 200, 26, 200, 0, 0, 200, 199, 0, 15] };
const select = buildings({ ...tile('building', [roof]), y: 8192 });
const address = {
  number: '12',
  street: 'Example St',
  city: 'Test',
  state: 'OR',
  zip: '97000',
  local: false,
};
const at = (fields: Fields, x = 150) => ({ geometry: [9, 4 * x, 600], fields });
const labels = (n: string, x = 150) => ({
  ...tile('housenumber', [{ geometry: [9, 8 * x, 1200], fields: { housenumber: n } }]),
  y: 32768,
});
const addresses = (...items: Feature[]) => ({ ...tile('address', items), y: 16384 });

test('a click anywhere inside a single roof selects its matching address, independent of the label anchor', () => {
  const a = addresses(at(address));
  const expected = { street: '12 Example St', locality: 'Test, OR 97000' };
  let seed = 42;
  const inner = () => 101 + ((seed = (seed * 16807) % 2147483647) % 98);
  for (let i = 0; i < 150; i++) {
    const hit = select({ x: inner(), y: inner() })!;
    assert.deepEqual(hit.resolve([a], [labels('12')]), expected);
  }
  const hit = select({ x: 150, y: 150 })!;
  assert.deepEqual(
    hit.resolve([addresses(at(address), at({ ...address, local: true }))], [labels('12')]),
    expected,
  );
  assert.equal(select({ x: 201, y: 150 }), undefined);
  assert.equal(buildings(tile('building', [roof, roof]))({ x: 150, y: 150 }), undefined);
  assert.deepEqual(streetTile(0, 0), { x: 8192, y: 8192, point: { x: 0, y: 0 } });
});

test('an isolated point just inside a wall needs a matching number well inside the house', () => {
  const hit = select({ x: 120, y: 150 })!;
  const edge = addresses(at(address, 199));
  const expected = { street: '12 Example St', locality: 'Test, OR 97000' };
  assert.deepEqual(hit.resolve([edge], [labels('12')]), expected);
  assert.equal(hit.resolve([edge], [labels('12', 101)]), undefined);
  assert.equal(hit.resolve([edge], [labels('13')]), undefined);
  assert.equal(hit.resolve([edge], []), undefined);
  // At the equator five source units measure just under three metres.
  const withNeighbor = (left: number) => {
    const neighbor = { geometry: [9, 2 * left, 200, 26, 200, 0, 0, 200, 199, 0, 15] };
    const choose = buildings({ ...tile('building', [roof, neighbor]), y: 8192 });
    return choose({ x: 120, y: 150 })!.resolve([edge], [labels('12')]);
  };
  assert.equal(withNeighbor(200), undefined);
  assert.equal(withNeighbor(204), undefined);
  assert.deepEqual(withNeighbor(205), expected);
});

test('a missing number, disagreement, unit, boundary point or additional address blocks copying', () => {
  const hit = select({ x: 150, y: 150 })!;
  const a = addresses(at(address));
  assert.equal(hit.resolve([a], []), undefined);
  assert.equal(hit.resolve([a], [labels('13')]), undefined);
  for (const data of [
    addresses(),
    addresses(at(address, 100)),
    addresses(at(address, 200)),
    addresses(at(address, 201)),
    addresses(at(address, 101), at({ local: true })),
    addresses(at(address), at({ local: true })),
    addresses(at(address), at(address, 158)),
    addresses(at(address), at({ ...address, street: 'Another St', local: true })),
    addresses(at(address), at({ local: false }, 201)),
  ]) {
    assert.equal(hit.resolve([data], [labels('12')]), undefined);
  }
});

test('the private tile supplies both layers at zoom 15 without overriding a public conflict', () => {
  const hit = select({ x: 135, y: 135 })!;
  const point = addresses(at({ ...address, local: 'dispatch' }));
  const label = tile('housenumber', [at({ housenumber: '12' })]);
  const data = new Uint8Array(point.data.byteLength + label.data.byteLength);
  data.set(new Uint8Array(point.data));
  data.set(new Uint8Array(label.data), point.data.byteLength);
  const paired = { ...addresses(), extra: data.buffer };
  const expected = { street: '12 Example St', locality: 'Test, OR 97000' };
  assert.deepEqual(hit.resolve([paired], []), expected);
  assert.equal(hit.resolve([paired], [labels('14')]), undefined);
  for (const base of [
    addresses(at({ ...address, street: 'Other St' })),
    addresses(at({ local: false })),
  ]) {
    assert.equal(hit.resolve([{ ...base, extra: data.buffer }], []), undefined);
  }
  // The neighboring tile returned only the public fallback during a refresh.
  // Either order must exclude the incomplete generation and its label.
  const other = { ...addresses(), x: 1 };
  assert.deepEqual(hit.resolve([paired, { ...other, extra: new ArrayBuffer(0) }], []), expected);
  assert.equal(hit.resolve([paired, other], []), undefined);
  assert.equal(hit.resolve([other, paired], []), undefined);
  assert.deepEqual(
    hit.resolve([{ ...addresses(at(address)), extra: data.buffer }, other], [labels('12')]),
    expected,
  );
});
