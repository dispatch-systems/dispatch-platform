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

/** Convert the selected HSV to the same six digits the server scores. */
export function hex({ hue, saturation }: Tint, brightness: number) {
  function channel(offset: number) {
    const k = (offset + hue / 60) % 6;
    const strength = 1 - saturation * Math.max(0, Math.min(k, 4 - k, 1));
    return Math.round(((255 * brightness) / 100) * strength)
      .toString(16)
      .padStart(2, '0');
  }
  return (channel(5) + channel(3) + channel(1)).toUpperCase();
}
