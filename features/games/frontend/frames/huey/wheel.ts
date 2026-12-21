/** Hue runs clockwise, starting at two o'clock. The distance from white is saturation. */
export type Tint = { hue: number; saturation: number };

export function atPoint(x: number, y: number, previous: number): Tint {
  const distance = Math.hypot(x, y);
  return {
    hue: distance ? ((Math.atan2(y, x) * 180) / Math.PI + 390) % 360 : previous,
    saturation: Math.min(1, distance),
  };
}

export function marker({ hue, saturation }: Tint) {
  const angle = ((hue - 30) * Math.PI) / 180;
  return { x: saturation * Math.cos(angle), y: saturation * Math.sin(angle) };
}

/** Unrounded sRGB channels at full brightness, shared by the wheel and the guess. */
export function channels({ hue, saturation }: Tint) {
  function channel(offset: number) {
    const k = (offset + hue / 60) % 6;
    return 1 - saturation * Math.max(0, Math.min(k, 4 - k, 1));
  }
  return [channel(5), channel(3), channel(1)] as const;
}

export function hex(tint: Tint, brightness: number) {
  return channels(tint)
    .map((value) =>
      Math.round(((255 * brightness) / 100) * value)
        .toString(16)
        .padStart(2, '0'),
    )
    .join('')
    .toUpperCase();
}

/** A tenth of a degree or percent is fine enough to recover every 8-bit sRGB channel.
 * Keep the wheel direction when a neutral color has no hue of its own. */
export function fromHex(value: string, previous: Tint) {
  if (!/^#?[a-f\d]{6}$/i.test(value)) return;
  const rgb = Number.parseInt(value.replace('#', ''), 16);
  const r = rgb >> 16;
  const g = (rgb >> 8) & 255;
  const b = rgb & 255;
  const max = Math.max(r, g, b);
  const span = max - Math.min(r, g, b);
  let hue = previous.hue;
  if (span) {
    const sector = max === r ? (g - b) / span : max === g ? 2 + (b - r) / span : 4 + (r - g) / span;
    hue = ((Math.round(sector * 600) + 3600) % 3600) / 10;
  }
  return {
    hue,
    saturation: max ? Math.round((span / max) * 1000) / 1000 : previous.saturation,
    brightness: Math.round((max / 255) * 1000) / 10,
  };
}
