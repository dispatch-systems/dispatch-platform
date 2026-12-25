import { createElement } from 'react';
import { component, loads } from '../../../core/shell/frontend/runtime/code.js';
import type { FrontendFeature } from '../../../core/shell/frontend/runtime/slots.js';

const load = loads(() => import('./index.js'));
const CortexCard = component(load, (module) => module.CortexCard);
const read = '/api/dsp/connections/cortex';

export const feature: FrontendFeature = {
  name: 'cortex',
  connectionCard: {
    provider: 'cortex',
    read,
    load,
    render: (context) => createElement(CortexCard, { ...context, read }),
  },
  platformSlots: () => import('./platform-slots.js'),
  errors: {
    cortex_station_unavailable:
      'Your saved station was not found in Cortex. Check your DSP profile and Cortex access.',
    cortex_provider_ambiguous:
      'Cortex could not identify your DSP. Check your DSP name and abbreviation.',
    cortex_throttled: "Cortex is limiting how often it's read.",
  },
  scheduleIssues: {
    schedule_meals_required: 'Connect Cortex before enabling Meal Break collections.',
    schedule_routes_required: 'Connect Cortex before enabling route collections.',
    schedule_daily_performance_required:
      'Connect Cortex before enabling Daily Performance collections.',
    schedule_weekly_scorecard_required:
      'Connect Cortex before enabling Weekly Scorecard collections.',
    schedule_dvic_required: 'Connect Cortex before enabling DVIC collections.',
    schedule_associates_required: 'Connect Cortex before enabling roster collections.',
    schedule_vans_required: 'Connect Cortex before enabling van collections.',
    schedule_shifts_required: 'Connect Cortex before enabling schedule collections.',
  },
};
