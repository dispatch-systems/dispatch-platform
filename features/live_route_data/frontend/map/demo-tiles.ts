/**
 * Builds lower-zoom (z < 14) MVT tiles on the fly from the 12 bundled z14 demo tiles
 * so the offline demo keeps its full basemap (parks, water, roads, labels) when zoomed out.
 */

type RawFeature = {
  id?: bigint;
  tags: number[];
  type: number;
  geometry: number[];
};

type RawLayer = {
  name: string;
  version: number;
  extent: number;
  keys: Uint8Array[];
  values: Uint8Array[];
  features: RawFeature[];
};

const SKIP_AT_LOW_ZOOM = new Set(['building', 'housenumber']);
const textDecoder = new TextDecoder();
const textEncoder = new TextEncoder();

class Reader {
  pos = 0;
  constructor(
    readonly buf: Uint8Array,
    readonly end = buf.length,
  ) {}

  varint(): number {
    let result = 0;
    let shift = 0;
    while (this.pos < this.end) {
      const byte = this.buf[this.pos++]!;
      result |= (byte & 0x7f) << shift;
      if ((byte & 0x80) === 0) return result >>> 0;
      shift += 7;
    }
    return result >>> 0;
  }

  varint64(): bigint {
    let result = 0n;
    let shift = 0n;
    while (this.pos < this.end) {
      const byte = this.buf[this.pos++]!;
      result |= BigInt(byte & 0x7f) << shift;
      if ((byte & 0x80) === 0) return result;
      shift += 7n;
    }
    return result;
  }

  bytes(): Uint8Array {
    const len = this.varint();
    const slice = this.buf.subarray(this.pos, this.pos + len);
    this.pos += len;
    return slice;
  }

  packedVarints(): number[] {
    const len = this.varint();
    const stop = this.pos + len;
    const out: number[] = [];
    while (this.pos < stop) out.push(this.varint());
    return out;
  }

  skip(wire: number) {
    if (wire === 0) this.varint64();
    else if (wire === 1) this.pos += 8;
    else if (wire === 2) this.pos += this.varint();
    else if (wire === 5) this.pos += 4;
  }
}

class Writer {
  private buf = new Uint8Array(4096);
  private len = 0;

  private grow(extra: number) {
    if (this.len + extra <= this.buf.length) return;
    let next = this.buf.length * 2;
    while (next < this.len + extra) next *= 2;
    const copy = new Uint8Array(next);
    copy.set(this.buf.subarray(0, this.len));
    this.buf = copy;
  }

  varint(n: number) {
    let v = n >>> 0;
    this.grow(5);
    while (v >= 0x80) {
      this.buf[this.len++] = (v & 0x7f) | 0x80;
      v >>>= 7;
    }
    this.buf[this.len++] = v;
  }

  varint64(n: bigint) {
    let v = n;
    this.grow(10);
    while (v >= 0x80n) {
      this.buf[this.len++] = Number(v & 0x7fn) | 0x80;
      v >>= 7n;
    }
    this.buf[this.len++] = Number(v);
  }

  bytesField(field: number, data: Uint8Array) {
    this.varint((field << 3) | 2);
    this.varint(data.length);
    this.grow(data.length);
    this.buf.set(data, this.len);
    this.len += data.length;
  }

  varintField(field: number, value: number) {
    this.varint(field << 3);
    this.varint(value);
  }

  varint64Field(field: number, value: bigint) {
    this.varint(field << 3);
    this.varint64(value);
  }

  packedField(field: number, values: number[]) {
    if (!values.length) return;
    const inner = new Writer();
    for (const v of values) inner.varint(v);
    this.bytesField(field, inner.finish());
  }

  finish(): Uint8Array {
    return this.buf.subarray(0, this.len);
  }
}

function parseFeature(bytes: Uint8Array): RawFeature {
  const r = new Reader(bytes);
  const feature: RawFeature = { tags: [], type: 0, geometry: [] };
  while (r.pos < r.end) {
    const tag = r.varint();
    const field = tag >>> 3;
    const wire = tag & 7;
    if (field === 1 && wire === 0) feature.id = r.varint64();
    else if (field === 2 && wire === 2) feature.tags = r.packedVarints();
    else if (field === 3 && wire === 0) feature.type = r.varint();
    else if (field === 4 && wire === 2) feature.geometry = r.packedVarints();
    else r.skip(wire);
  }
  return feature;
}

function parseLayer(bytes: Uint8Array): RawLayer | null {
  const r = new Reader(bytes);
  const layer: RawLayer = {
    name: '',
    version: 2,
    extent: 4096,
    keys: [],
    values: [],
    features: [],
  };
  const featureSlices: Uint8Array[] = [];
  while (r.pos < r.end) {
    const tag = r.varint();
    const field = tag >>> 3;
    const wire = tag & 7;
    if (field === 1 && wire === 2) layer.name = textDecoder.decode(r.bytes());
    else if (field === 2 && wire === 2) featureSlices.push(r.bytes());
    else if (field === 3 && wire === 2) layer.keys.push(r.bytes());
    else if (field === 4 && wire === 2) layer.values.push(r.bytes());
    else if (field === 5 && wire === 0) layer.extent = r.varint();
    else if (field === 15 && wire === 0) layer.version = r.varint();
    else r.skip(wire);
  }
  if (!layer.name || SKIP_AT_LOW_ZOOM.has(layer.name)) return null;
  for (const slice of featureSlices) layer.features.push(parseFeature(slice));
  return layer;
}

function parseTile(buffer: ArrayBuffer): RawLayer[] {
  const r = new Reader(new Uint8Array(buffer));
  const layers: RawLayer[] = [];
  while (r.pos < r.end) {
    const tag = r.varint();
    const field = tag >>> 3;
    const wire = tag & 7;
    if (field === 3 && wire === 2) {
      const layer = parseLayer(r.bytes());
      if (layer) layers.push(layer);
    } else {
      r.skip(wire);
    }
  }
  return layers;
}

const unzigzag = (n: number) => (n >>> 1) ^ -(n & 1);
const zigzag = (n: number) => ((n << 1) ^ (n >> 31)) >>> 0;

function scaleGeometry(
  geom: number[],
  extent: number,
  ox: number,
  oy: number,
  scale: number,
): number[] {
  const out: number[] = [];
  let cx = 0;
  let cy = 0;
  let px = 0;
  let py = 0;
  const xBase = ox * extent;
  const yBase = oy * extent;
  let i = 0;
  while (i < geom.length) {
    const cmdInt = geom[i++]!;
    const cmd = cmdInt & 7;
    const count = cmdInt >>> 3;
    out.push(cmdInt);
    if (cmd === 1 || cmd === 2) {
      for (let k = 0; k < count; k++) {
        cx += unzigzag(geom[i++]!);
        cy += unzigzag(geom[i++]!);
        const tx = Math.round(((cx + xBase) * 4096) / (extent * scale));
        const ty = Math.round(((cy + yBase) * 4096) / (extent * scale));
        out.push(zigzag(tx - px), zigzag(ty - py));
        px = tx;
        py = ty;
      }
    }
  }
  return out;
}

function encodeLayer(layer: RawLayer): Uint8Array {
  const w = new Writer();
  w.varintField(15, layer.version);
  w.bytesField(1, textEncoder.encode(layer.name));
  for (const feature of layer.features) {
    const fw = new Writer();
    if (feature.id !== undefined) fw.varint64Field(1, feature.id);
    fw.packedField(2, feature.tags);
    fw.varintField(3, feature.type);
    fw.packedField(4, feature.geometry);
    w.bytesField(2, fw.finish());
  }
  for (const key of layer.keys) w.bytesField(3, key);
  for (const value of layer.values) w.bytesField(4, value);
  w.varintField(5, 4096);
  return w.finish();
}

export function mergeDemoChildren(
  z: number,
  x: number,
  y: number,
  children: Array<{ x: number; y: number; data: ArrayBuffer }>,
): ArrayBuffer {
  if (!children.length) return new ArrayBuffer(0);
  const scale = 2 ** (14 - z);
  const baseX = x * scale;
  const baseY = y * scale;
  const merged = new Map<string, RawLayer>();

  for (const child of children) {
    const ox = child.x - baseX;
    const oy = child.y - baseY;
    for (const layer of parseTile(child.data)) {
      let target = merged.get(layer.name);
      if (!target) {
        target = {
          name: layer.name,
          version: layer.version,
          extent: 4096,
          keys: [],
          values: [],
          features: [],
        };
        merged.set(layer.name, target);
      }
      const keyOffset = target.keys.length;
      const valOffset = target.values.length;
      target.keys.push(...layer.keys);
      target.values.push(...layer.values);
      for (const feature of layer.features) {
        const tags = new Array<number>(feature.tags.length);
        for (let t = 0; t < feature.tags.length; t += 2) {
          tags[t] = feature.tags[t]! + keyOffset;
          tags[t + 1] = feature.tags[t + 1]! + valOffset;
        }
        target.features.push({
          id: feature.id,
          type: feature.type,
          tags,
          geometry: scaleGeometry(feature.geometry, layer.extent, ox, oy, scale),
        });
      }
    }
  }

  const out = new Writer();
  for (const layer of merged.values()) out.bytesField(3, encodeLayer(layer));
  return new Uint8Array(out.finish()).buffer;
}
