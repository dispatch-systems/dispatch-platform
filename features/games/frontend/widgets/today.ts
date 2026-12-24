/**
 * How many of `count` games go across a widget of `columns` by `rows`: all of them in one line
 * where each has half a cell, unless it is taller, and else as many as make the largest rings, in
 * full lines. A cell is about square, and its header, and its foot, takes a third of a row.
 */
export function across(count: number, columns: number, rows: number) {
  if (rows < 3 && columns >= count / 2) return count;
  const height = rows - (rows > 1 && columns > 1 ? 0.7 : 0.35);
  const size = (wide: number) => Math.min(columns / wide, height / Math.ceil(count / wide));
  let best = 1;
  for (let wide = 2; wide <= count; wide++)
    if (count % wide === 0 && size(wide) > size(best)) best = wide;
  return best;
}

/** 1st, 2nd, 3rd, 4th, 11th, 21st. */
export function place(rank: number) {
  const teen = Math.floor(rank / 10) % 10 === 1;
  return `${rank}${(!teen && ['', 'st', 'nd', 'rd'][rank % 10]) || 'th'}`;
}
