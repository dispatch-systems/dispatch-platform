import { useData } from '../../../core/shell/frontend/runtime/data-reads.js';
import type { LiveRouteDetail, LiveRoutes } from './index.js';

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
