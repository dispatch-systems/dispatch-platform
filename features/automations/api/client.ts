import { wordedApi } from '../../../core/shell/frontend/runtime/api.js';
import { useData } from '../../../core/shell/frontend/runtime/data-reads.js';
import type {
  Automation,
  AutomationInput,
  AutomationsOverview,
  History,
  Preview,
} from './index.js';

// Automations's endpoints, as its screens call them.

const call = wordedApi({
  automations_not_found: 'That automation was deleted.',
  automations_phone_off: 'Dispatch Phone is off for this DSP.',
  automations_no_workspace: 'Choose a connected Slack workspace and sender.',
  automations_no_phone: 'Choose a phone to send from.',
  automations_test_refused: 'You can’t send a test from this sender.',
  invalid_input: 'Check the message, time and delivery settings.',
});

export const automationsUrl = '/api/dsp/automations';
/** The DSP's automations, and the templates one is made from. */
export const useAutomations = () => useData<AutomationsOverview>(automationsUrl);
const previewUrl = `${automationsUrl}/preview`;
/** Whom `message` would go to tomorrow, and how it would read to each: the last one read stays
 * until the next is. */
export const usePreview = (
  message: string,
  backups: boolean,
  template: string,
  names: boolean,
  daysOff: boolean,
) =>
  useData<Preview>(
    `${previewUrl}?${new URLSearchParams({ message, template, names: names ? '1' : '0', daysOff: daysOff ? '1' : '0', backups: backups ? '1' : '0' })}`,
    0,
    undefined,
    previewUrl,
  );
/** The automation's latest runs. */
export const useHistory = (id: string) =>
  useData<History>(`${automationsUrl}/${encodeURIComponent(id)}/runs`);

export const addAutomation = (template: string, input: AutomationInput) =>
  call<Automation>(automationsUrl, { template, ...input });
export const saveAutomation = (id: string, input: AutomationInput) =>
  call<Automation>(`${automationsUrl}/${encodeURIComponent(id)}/save`, input);
export const deleteAutomation = (id: string) =>
  call(`${automationsUrl}/${encodeURIComponent(id)}/delete`, {});
export const sendTest = (
  template: string,
  message: string,
  phone: string,
  to: string,
  chat?: { team: string; sender: string },
) => call(`${automationsUrl}/test`, { template, message, phone, to, ...chat });
