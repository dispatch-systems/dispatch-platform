import { useData } from '../../../core/shell/frontend/runtime/data-reads.js';
import type { AutomationsSummary } from './generated/AutomationsSummary.js';

// Automations's endpoints, as its screens call them.

export const automationsSummaryUrl = '/api/dsp/automations';
/** What Automations holds for the DSP in view. */
export const useAutomationsSummary = () => useData<AutomationsSummary>(automationsSummaryUrl);
