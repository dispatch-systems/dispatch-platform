/** Draw in a 600 × 400 coordinate system at triple resolution, independent of theme and DPR. */
export function card(canvas: HTMLCanvasElement) {
  const ctx = canvas.getContext('2d');
  if (!ctx) throw new Error('Canvas unavailable');
  const c = ctx;
  c.setTransform(3, 0, 0, 3, 0, 0);
  const white = '#f8faff',
    dim = '#b4bedb';
  function box(
    x: number,
    y: number,
    w: number,
    h: number,
    r: number,
    color: string | CanvasGradient,
  ) {
    c.beginPath();
    c.roundRect(x, y, w, h, r);
    c.fillStyle = color;
    c.fill();
  }
  function glow(x: number, y: number, radius: number, color: string) {
    const gradient = c.createRadialGradient(x, y, 0, x, y, radius);
    gradient.addColorStop(0, color);
    gradient.addColorStop(1, 'transparent');
    box(0, 0, 600, 400, 0, gradient);
  }
  function label(
    text: string,
    x: number,
    y: number,
    size: number,
    color: string,
    weight: number,
    spacing: number,
    align: CanvasTextAlign = 'left',
    width = 600,
  ) {
    c.fillStyle = color;
    c.font = weight + ' ' + size + 'px Inter, sans-serif';
    c.letterSpacing = spacing + 'px';
    c.textAlign = align;
    c.fillText(text, x, y, width);
  }
  function sparkle(x: number, y: number, r: number, color: string) {
    c.save();
    c.translate(x, y);
    c.beginPath();
    c.moveTo(0, -r);
    for (let i = 0; i < 4; i++) {
      c.quadraticCurveTo(0, 0, r, 0);
      c.rotate(Math.PI / 2);
    }
    c.fillStyle = color;
    c.fill();
    c.restore();
  }
  return { c, box, glow, label, sparkle, white, dim };
}
