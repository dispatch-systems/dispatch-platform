import type { Map } from 'maplibre-gl';
import { HIGHWAY_SHIELD } from './roads.js';

/** MapLibre caches each label and palette once for the lifetime of the style. */
export function installMarkerIcons(map: Map) {
  const canvas = document.createElement('canvas');
  const pixelRatio = 2;
  canvas.width = canvas.height = 34 * pixelRatio;
  const ctx = canvas.getContext('2d', { willReadFrequently: true });
  if (!ctx) return;
  ctx.scale(pixelRatio, pixelRatio);
  ctx.textAlign = 'center';

  const disc = (radius: number, color: string) => {
    ctx.fillStyle = color;
    ctx.beginPath();
    ctx.arc(17, 17, radius, 0, Math.PI * 2);
    ctx.fill();
  };

  map.setMissingStyleImageResolver((id) => {
    if (id === HIGHWAY_SHIELD) {
      ctx.clearRect(0, 0, 34, 34);
      ctx.beginPath();
      ctx.roundRect(0.5, 0.5, 31, 19, 6);
      ctx.fillStyle = '#344b64';
      ctx.fill();
      ctx.strokeStyle = '#83a7c7';
      ctx.stroke();
      map.addImage(id, ctx.getImageData(0, 0, 32 * pixelRatio, 20 * pixelRatio), {
        pixelRatio,
        stretchX: [[14, 50]],
        stretchY: [[14, 26]],
      });
      return;
    }
    const parts = /^route:(#[\da-f]{6}):(#[\da-f]{6}):(#[\da-f]{6}):(.+)$/i.exec(id);
    if (!parts) return;
    const [, edge, fill, ink, label] = parts;
    if (!edge || !fill || !ink || !label) return;
    ctx.clearRect(0, 0, 34, 34);
    disc(17, edge);
    disc(15, fill);
    ctx.fillStyle = ink;
    ctx.font = /^\d+$/.test(label) ? '600 15px Inter, sans-serif' : '600 13px Inter, sans-serif';
    const { actualBoundingBoxAscent, actualBoundingBoxDescent } = ctx.measureText(label);
    ctx.fillText(label, 17, 17 + (actualBoundingBoxAscent - actualBoundingBoxDescent) / 2, 25);
    map.addImage(id, ctx.getImageData(0, 0, canvas.width, canvas.height), { pixelRatio });
  });
}
