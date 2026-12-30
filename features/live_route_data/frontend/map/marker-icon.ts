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
    const parts = /^(?:route|last):(#[\da-f]{6}):(#[\da-f]{6}):(#[\da-f]{6}):(.+)$/i.exec(id);
    if (!parts) return;
    const [, edge, fill, ink, label] = parts;
    if (!edge || !fill || !ink || !label) return;
    ctx.clearRect(0, 0, 34, 34);
    disc(17, edge);
    const stale = id.startsWith('last:');
    ctx.globalAlpha = stale ? 0.58 : 1;
    disc(15, fill);
    ctx.globalAlpha = 1;
    ctx.fillStyle = stale ? (edge === '#ffffff' ? '#111827' : '#ffffff') : ink;
    ctx.font = /^\d+$/.test(label) ? '600 15px Inter, sans-serif' : '600 13px Inter, sans-serif';
    const { actualBoundingBoxAscent, actualBoundingBoxDescent } = ctx.measureText(label);
    ctx.fillText(label, 17, 17 + (actualBoundingBoxAscent - actualBoundingBoxDescent) / 2, 25);
    if (stale) {
      // Draw inside the same sprite so the marker's geographic center stays fixed.
      ctx.save();
      ctx.beginPath();
      ctx.arc(27, 27, 6, 0, 2 * Math.PI);
      ctx.fillStyle = '#ffffff';
      ctx.fill();
      ctx.strokeStyle = '#374151';
      ctx.lineWidth = 1.5;
      ctx.stroke();
      ctx.beginPath();
      ctx.moveTo(27, 23.5);
      ctx.lineTo(27, 27);
      ctx.lineTo(29.5, 28.5);
      ctx.stroke();
      ctx.restore();
    }
    map.addImage(id, ctx.getImageData(0, 0, canvas.width, canvas.height), { pixelRatio });
  });
}
