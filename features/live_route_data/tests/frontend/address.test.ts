import assert from 'node:assert/strict';
import test from 'node:test';
import { survey } from '../../tooling/survey.js';
import { nearby } from '../../frontend/map/nearby.js';
import { PbfWriter } from 'pbf';
import { buildings, streetTile } from '../../api/address.js';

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
            feature.writeVarintField(3, name === 'building' || name === 'footprint' ? 3 : 1);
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
  assert.equal(buildings(tile('building', [roof, roof]))({ x: 150, y: 150 }), null);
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

test('a public gap selects the same number as a street building and a stale overlap blocks it', () => {
  const missing = {
    ...tile('footprint', [{ geometry: [9, 800, 800, 26, 800, 0, 0, 800, 799, 0, 15] }]),
    y: 32768,
  };
  const p = { x: 150, y: 150 };
  const streets = buildings({ ...tile('building', []), y: 8192 });
  assert.equal(streets(p), undefined);
  assert.equal(
    streets(p, missing)?.resolve([addresses(at(address))], [labels('12')])?.street,
    '12 Example St',
  );
  assert.equal(select(p, missing), null);
  const streetHit = select(p)!;
  assert.equal(streetHit.resolve([addresses(at(address))], [labels('12'), missing]), undefined);
  assert.equal(select({ x: 200, y: 150 })?.resolve([addresses()], [labels('12')]), undefined);
});

const signal = new AbortController().signal;
const side = 32768 * 4096;
const degrees = (offset: number) => (offset / side) * 360;
const latitude = (offset: number) =>
  (Math.atan(Math.sinh((-offset / side) * 2 * Math.PI)) * 180) / Math.PI;
const point = (x: number, y: number, fields: Fields = address) => ({
  geometry: [9, x * 2, y * 2],
  fields,
});
const center = 16384;

test('nearby finds the nearest complete address across seams with a bounded set of reads', async () => {
  const read = async (x: number, y: number) => ({
    ...addresses(point(x === center ? 350 : 4076, y === center ? 350 : 4076)),
    x,
    y,
  });
  let seed = 65;
  const offset = () => ((seed = (seed * 16807) % 2147483647) % 800) - 400;
  for (let i = 0; i < 150; i++) {
    const a = offset(),
      b = offset();
    const seen = new Set<string>();
    const result = await nearby(
      degrees(a),
      latitude(b),
      (x, y) => {
        assert.ok(!seen.has(x + ',' + y));
        seen.add(x + ',' + y);
        return read(x, y);
      },
      signal,
    );
    assert.ok(seen.size <= 4);
    const dx = Math.min(Math.abs(a + 20), Math.abs(a - 350));
    const dy = Math.min(Math.abs(b + 20), Math.abs(b - 350));
    const feet = Math.round((Math.hypot(dx, dy) * 40075016.68558) / side / 0.3048);
    assert.equal(result?.nearby?.feet, feet > 500 ? undefined : feet);
  }
});

test('a nearby result skips coincident vetoes, checks shared points, and never guesses past the limit', async () => {
  const here = degrees(1800),
    north = latitude(1800);
  let calls = 0;
  const result = await nearby(
    here,
    north,
    async (x, y) => {
      calls++;
      return {
        ...addresses(point(1801, 1800), point(1802, 1800), point(1840, 1800)),
        x,
        y,
        extra: addresses(
          point(1801, 1800, { local: true }),
          point(1802, 1800, { ...address, number: '99' }),
          point(1810, 1800, { ...address, number: '13' }),
        ).data,
      };
    },
    signal,
  );
  assert.equal(calls, 1);
  assert.equal(result?.street, '13 Example St');
  assert.equal(result?.nearby?.feet, 10);
  assert.equal(
    await nearby(here, north, async (x, y) => ({ ...addresses(point(2500, 1800)), x, y }), signal),
    undefined,
  );
  await assert.rejects(
    nearby(
      here,
      north,
      async () => {
        throw new Error('unavailable');
      },
      signal,
    ),
  );
});

test('a partial private refresh at an edge cannot win over a complete public point', async () => {
  const found = await nearby(
    degrees(8),
    latitude(1800),
    async (x, y) =>
      x === center
        ? {
            ...addresses(point(180, 1800)),
            x,
            y,
            extra: addresses(point(22, 1800, { ...address, number: '88' })).data,
          }
        : { ...addresses(point(4060, 1800, { ...address, number: '44' })), x, y },
    signal,
  );
  assert.equal(found?.street, '44 Example St');
  const cancelled = new AbortController();
  await assert.rejects(
    nearby(
      degrees(8),
      latitude(1800),
      async (x, y) => {
        cancelled.abort();
        return { ...addresses(point(25, 1800)), x, y };
      },
      cancelled.signal,
    ),
    { name: 'AbortError' },
  );
});

const park = {
  number: '12',
  street: 'EXAMPLE ST',
  city: 'TEST',
  state: 'OR',
  zip: '97000',
  parkNumber: '5200',
  parkStreet: 'N MAIN RD',
};

test('a verified park address changes only the copy text at its exact public point', () => {
  const hit = select({ x: 130, y: 145 })!;
  const base = addresses(at(address, 150.5));
  const prefer = (...items: Feature[]) => ({ ...base, extra: tile('park', items).data });
  const match = at(park, 150.5);
  const shared = prefer(match);
  assert.deepEqual(hit.resolve([shared], [labels('12')]), {
    street: '5200 N MAIN RD SPC 12',
    locality: 'Test, OR 97000',
  });
  const corroborated = (x: number) => ({
    ...addresses(at(address, 150.5), at({ ...address, local: true }, x)),
    extra: shared.extra,
  });
  assert.equal(hit.resolve([corroborated(150.5)], [labels('12')])?.street, '5200 N MAIN RD SPC 12');
  assert.equal(hit.resolve([corroborated(151)], [labels('12')])?.street, '12 Example St');
  assert.equal(hit.resolve([shared], [labels('5200')]), undefined);
  assert.equal(hit.resolve([{ ...addresses(), extra: shared.extra }], [labels('12')]), undefined);
  const plain = '12 Example St';
  for (const stale of [
    prefer(at(park)),
    prefer(match, match),
    ...Object.keys(park).map((key) => prefer(at({ ...park, [key]: '' }, 150.5))),
    prefer(at({ ...park, street: 'ANOTHER RD' }, 150.5)),
    prefer(at({ ...park, zip: '97001' }, 150.5)),
    prefer(at({ ...park, parkNumber: '5.2' }, 150.5)),
  ])
    assert.equal(hit.resolve([stale], [labels('12')])?.street, plain);
  assert.equal(hit.resolve([shared, { ...addresses(), x: 1 }], [labels('12')])?.street, plain);
  assert.equal(hit.resolve([base], [labels('12')])?.street, plain);
});

test('nearby keeps the public distance, honors vetoes and drops park text on a partial refresh', async () => {
  const extra = tile('park', [point(22, 1800, park)]).data;
  const lookup = (complete: boolean, conflict = false) =>
    nearby(
      degrees(32),
      latitude(1800),
      async (x, y) => {
        if (x !== center)
          return { ...addresses(), x, y, extra: complete ? new ArrayBuffer(0) : undefined };
        const items = [point(22, 1800), point(22, 1800, { ...address, local: true })];
        if (conflict) items.push(point(22, 1800, { ...address, number: '13' }));
        return { ...addresses(...items), x, y, extra };
      },
      signal,
    );
  const result = await lookup(true);
  assert.equal(result?.street, '5200 N MAIN RD SPC 12');
  assert.equal(result?.nearby?.feet, 10);
  assert.equal((await lookup(false))?.street, '12 Example St');
  assert.equal(await lookup(true, true), undefined);
});

test('the survey keeps wall vetoes and competing buildings across spatial bins', () => {
  const encoded = (row: { data: ArrayBuffer }) => Buffer.from(row.data).toString('base64');
  const square = (left: number) => ({
    geometry: [9, left * 2, 200, 26, 182, 0, 0, 200, 181, 0, 15],
  });
  const check = (neighbor: number, edge: number) => {
    // The first house ends at 191. A second point at 192 is in a different bin
    // but is still within a metre. Other points exercise indexed queries.
    const others = Array.from({ length: 24 }, (_, i) => at(address, 500 + 3 * i));
    return survey({
      x: 0,
      y: 8192,
      streets: encoded(tile('building', [square(100), square(neighbor)])),
      tiles: {
        '16-0-32768': encoded(labels('12')),
        '15-0-16384': encoded(addresses(at(address, 190), at({ local: false }, edge), ...others)),
      },
    }).roofs[0]![3];
  };
  assert.deepEqual(check(196, 193), [
    'direct',
    '12',
    '12 Example St, Test, OR 97000',
    'Public map',
    true,
  ]);
  assert.equal(check(194, 193)[0], 'conflict');
  assert.equal(check(196, 192)[0], 'conflict');
});
