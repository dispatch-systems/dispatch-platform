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

// SVG meets the short dimension. Clamp both axes to the *visible* rectangle,
// including the space on either side of a square street tile on a wide screen.
export function fit(view: Frame, width: number, height: number): Frame {
  const clamp = (offset: number, span: number) => {
    const limit = Math.max(0, (view.zoom - span) / 2);
    return Math.max(-limit, Math.min(limit, offset));
  };
  return { zoom: view.zoom, x: clamp(view.x, width), y: clamp(view.y, height) };
}
