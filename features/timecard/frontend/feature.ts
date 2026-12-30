import { createElement } from 'react';
import { AlarmClock, CalendarDays } from 'lucide-react';
import { component, loads } from '../../../core/shell/frontend/runtime/code.js';
import type { DspView } from '../../../core/accounts/api/index.js';
import { begins, path } from '../../../core/shell/frontend/runtime/data-policy.js';
import { can } from '../../../core/shell/frontend/runtime/permissions.js';
import {
  settingsRead,
  sizesUpTo,
  type Access,
  type FrontendFeature,
} from '../../../core/shell/frontend/runtime/slots.js';
import {
  workHoursPath,
  employeesPath,
  mealBreaksPath,
  mealPeriodGapsPath,
  mealPeriodPath,
  paycomStatusPath,
} from '../api/urls.js';

declare module '../../../core/shell/frontend/runtime/slots.js' {
  interface DspPages {
    paycom: true;
  }
}

let pageReady: ((view: DspView) => boolean) | undefined;
const load = loads((access?: Access) =>
  import('./index.js').then(async (module) => {
    pageReady = module.isTimecardPageReady;
    if (access?.view) await module.preloadTimecardPage(access.view);
    return module;
  }),
);
const PaycomPage = component(load, (module) => module.PaycomPage);

export const feature: FrontendFeature = {
  name: 'timecard',
  routes: [
    {
      id: 'paycom',
      scope: 'dsp',
      label: 'Timecard',
      icon: CalendarDays,
      nav: true,
      tabs: true,
      feature: 'timecard',
      // The link stays put while a view loads; the page itself waits for the view.
      permission: ({ view }) => !view || can(view, 'timecard.view'),
      preload: load,
      render: ({ view }) => createElement(PaycomPage, { view }),
      ready: (view) => Boolean(pageReady?.(view)),
      // Start the small tab-specific read planner alongside the page, on first intent.
      // It rechecks the admitted view before warming any data.
      prefetch: ({ view, immediate }) => {
        void import('./prefetch.js').then(
          ({ prefetchTimecard }) => prefetchTimecard(view, immediate),
          () => {}, // A failed speculative load can retry when the page opens.
        );
      },
    },
  ],
  // Today's late DAs, as Meal Breaks lists them, for each member's Home page.
  widgets: [
    {
      id: 'timecard.late_das',
      label: 'Late DAs',
      icon: AlarmClock,
      sizes: sizesUpTo({ columns: 4, rows: 4 }, { columns: 2, rows: 2 }),
      permission: ({ view }) => can(view, 'timecard.view'),
      part: 'timecard.meal_breaks',
      load: () => import('./widgets/LateDasWidget.js').then((module) => module.LateDasWidget),
    },
  ],
  movedToSettings: { 'paycom-settings': 'timecard' },
  platformSlots: () => import('./platform-slots.js'),
  collected: () => import('./collected.js'),
  replies: () => import('../api/runtime.js'),
  scheduleIssues: {
    schedule_scope_required: 'Run an initial Meal Break collection to set up the DSP’s station.',
  },
  cache: {
    collected: [
      '/api/dsp/jobs',
      '/api/dsp/timecards',
      employeesPath,
      mealBreaksPath,
      paycomStatusPath,
      settingsRead,
    ],
    collection: (url, changes) => {
      const route = path(url);
      if (begins(url, paycomStatusPath, '/api/dsp/jobs')) return true;
      return changes.some((change) => {
        if (change.provider === 'all') return true;
        // The whole seven-day range, including individual Paycom corrections and
        // the latest schedule, shares a single read. No per-driver requests.
        // Schedules publish a week. Dated Cortex progress is for individual meal routes.
        if (route === workHoursPath)
          return (
            change.provider === 'paycom' || (change.provider === 'cortex' && !change.dates.length)
          );
        if (change.provider === 'cortex' && !route.startsWith(mealBreaksPath)) return false;
        // The period's gaps read who Paycom lists and none of its days, so an employee's days
        // arriving, many a second while Paycom is collected, leave them as they are.
        if (route === mealPeriodGapsPath && change.provider === 'paycom')
          return Boolean(change.roster);
        // A day's publication or match can change any summary whose pay period contains it.
        if (route === mealPeriodPath || route === mealPeriodGapsPath) return true;
        // Its settings list the roster's departments and stations.
        if (route === settingsRead) return Boolean(change.roster);
        if (route === employeesPath) return Boolean(change.roster);
        if (route.startsWith(`${employeesPath}/`))
          return (
            !change.employeeCode ||
            decodeURIComponent(route.slice(employeesPath.length + 1)) === change.employeeCode
          );
        const day = new URLSearchParams(url.split('?')[1]).get('date');
        return !day || !change.dates?.length || change.dates.includes(day);
      });
    },
    jobs: ['/api/dsp/jobs', paycomStatusPath],
    write: (write, url) => {
      // A Driver Match decision moves drivers between rows of the meal-break comparison, and
      // changes whose photo an employee shows.
      if (write.startsWith('/api/dsp/driver-match'))
        return begins(url, mealBreaksPath, employeesPath, workHoursPath);
      return undefined;
    },
  },
};
