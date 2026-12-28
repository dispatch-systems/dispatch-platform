import { createElement } from 'react';
import { MapPinned, RadioTower } from 'lucide-react';
import { component, loads } from '../../../core/shell/frontend/runtime/code.js';
import { hasFeature } from '../../../core/shell/frontend/runtime/features.js';
import { can, platformOwner } from '../../../core/shell/frontend/runtime/permissions.js';
import type { FrontendFeature } from '../../../core/shell/frontend/runtime/slots.js';

declare module '../../../core/shell/frontend/runtime/slots.js' {
  interface PlatformPages {
    'map-data': true;
  }
  interface DspPages {
    'live-routes': true;
  }
}

const history = loads(() => import('./history/MapDataPage.js'));
const MapData = component(history, (module) => module.MapDataPage);
const load = loads(() => import('./index.js'));
const Page = component(load, (module) => module.LiveRoutesPage);

export const feature: FrontendFeature = {
  name: 'live_route_data',
  icon: RadioTower,
  routes: [
    {
      id: 'map-data',
      scope: 'platform',
      label: 'Map Data',
      icon: MapPinned,
      nav: true,
      after: 'jobs',
      permission: platformOwner,
      preload: history,
      render: () => createElement(MapData),
    },
    {
      id: 'live-routes',
      scope: 'dsp',
      label: 'Live Routes',
      icon: MapPinned,
      feature: 'live_route_data',
      nav: true,
      fills: true,
      permission: ({ view }) => can(view, 'live_route_data.view'),
      preload: load,
      render: ({ view }) =>
        createElement(Page, {
          key: view.token,
          addressData: hasFeature(view, 'live_route_data.address_data'),
        }),
    },
  ],
  cache: {
    write: (write) => (write === '/api/dsp/live-routes/lookups' ? false : undefined),
  },
  longPolls: ['/api/dsp/live-route-updates'],
  errors: {
    map_history_unavailable: 'Map history unavailable.',
    live_routes_unavailable: 'Route unavailable.',
    live_route_data_days_required: 'Choose at least one day.',
    live_route_data_window_invalid: 'Stop must be after start.',
  },
};
