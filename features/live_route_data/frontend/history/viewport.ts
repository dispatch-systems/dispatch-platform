export type Frame = { x: number; y: number; zoom: number };
export const origin: Frame = { x: 0, y: 0, zoom: 1 };
// Offsets are fractions of the unscaled viewport. Scaling around the current
// center keeps a selected house in view and never pans beyond the tile.
export function frame(view: Frame, zoom: number, dx = 0, dy = 0): Frame {
  const z = Math.max(1, Math.min(16, zoom));
  const limit = (z - 1) / 2;
  const move = (initial: number, delta: number) =>
    Math.max(-limit, Math.min(limit, (initial * z) / view.zoom + delta));
  return { zoom: z, x: move(view.x, dx), y: move(view.y, dy) };
}
