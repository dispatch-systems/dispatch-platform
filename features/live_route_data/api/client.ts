import { picture } from '../../../core/shell/frontend/runtime/transfer.js';
import { api } from '../../../core/shell/frontend/runtime/api.js';
import { useData } from '../../../core/shell/frontend/runtime/data-reads.js';
import type { LiveRouteDetail, LiveRoutes, LiveStopDetails } from './index.js';

const fleet = '/api/dsp/live-routes';

// Never put locations, addresses or tracking numbers into the dashboard's session cache.
// The server owns the DSP's read cadence. Hidden tabs don't keep a route open.
export function useFleet() {
  return useData<LiveRoutes>(fleet, 30_000);
}
export function useRoute(id: string | undefined, intervalSeconds: number, opening: number) {
  const path = id ? fleet + '/' + encodeURIComponent(id) : '';
  return useData<LiveRouteDetail>(
    path,
    id ? Math.max(30, intervalSeconds) * 1000 : -1,
    undefined,
    path + '@' + opening,
  );
}
export function fetchStopDetails(
  routeId: string,
  stopId: string,
  signal?: AbortSignal,
): Promise<LiveStopDetails> {
  const path = fleet + '/' + encodeURIComponent(routeId) + '/stops/' + encodeURIComponent(stopId);
  return api<LiveStopDetails>(path, undefined, signal);
}

// The binary response uses the same active DSP view and session as the roster.
export async function fetchAddressTile(version: string, x: number, y: number, signal: AbortSignal) {
  const file = await picture(fleet + '/addresses/' + version + '/' + x + '/' + y, signal);
  if (!file.size) return new ArrayBuffer(0);
  return new Response(file.stream().pipeThrough(new DecompressionStream('gzip'))).arrayBuffer();
}
