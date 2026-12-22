import { useLayoutEffect, useRef, useState } from 'react';
import { atPoint, channels } from './wheel.js';

// Cache the geometry at the screen's resolution. A brightness drag only scales channels,
// and dragging the pin doesn't repaint the wheel at all.
function surface(size: number) {
  const full = new Float32Array(size * size * 3);
  for (let y = 0; y < size; y++) {
    const dy = (2 * y + 1) / size - 1;
    for (let x = 0; x < size; x++) {
      const dx = (2 * x + 1) / size - 1;
      if (dx * dx + dy * dy > 1 + 4 / size) continue;
      full.set(channels(atPoint(dx, dy, 0)), 3 * (y * size + x));
    }
  }
  const image = new ImageData(size, size);
  return (context: CanvasRenderingContext2D, brightness: number) => {
    const peak = (255 * brightness) / 100;
    for (let i = 0, j = 0; i < full.length; i += 3, j += 4) {
      image.data[j] = Math.round(full[i]! * peak);
      image.data[j + 1] = Math.round(full[i + 1]! * peak);
      image.data[j + 2] = Math.round(full[i + 2]! * peak);
      image.data[j + 3] = 255;
    }
    context.putImageData(image, 0, 0);
  };
}

// Every round of a day draws the same wheel, so the last one is kept between them.
let drawn: { size: number; paint: ReturnType<typeof surface> } | undefined;
function wheel(size: number) {
  if (drawn?.size !== size) drawn = { size, paint: surface(size) };
  return drawn.paint;
}

export function Spectrum({ brightness }: { brightness: number }) {
  const canvas = useRef<HTMLCanvasElement>(null);
  const [size, setSize] = useState(0);
  useLayoutEffect(() => {
    const observer = new ResizeObserver(([entry]) => {
      if (entry) setSize(Math.round(entry.contentRect.width * Math.min(devicePixelRatio, 2)));
    });
    observer.observe(canvas.current!);
    return () => observer.disconnect();
  }, []);
  const paint = size ? wheel(size) : null;
  useLayoutEffect(() => {
    const context = canvas.current?.getContext('2d');
    if (context) paint?.(context, brightness);
  }, [paint, brightness]);
  return <canvas aria-hidden="true" width={size} height={size} ref={canvas} />;
}
