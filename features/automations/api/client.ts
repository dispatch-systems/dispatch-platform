import { useEffect, useState } from 'react';
import { wordedApi } from '../../../core/shell/frontend/runtime/api.js';
import { useCachedData, useData } from '../../../core/shell/frontend/runtime/data-reads.js';
import type {
  Automation,
  AutomationInput,
  AutomationsOverview,
  History,
  Preview,
  Run,
  RunDetails,
  RunReview,
} from './index.js';

// Automations's endpoints, as its screens call them.

const call = wordedApi({
  automations_not_found: 'That automation was deleted.',
  automations_phone_off: 'Dispatch Phone is off for this DSP.',
  automations_no_workspace: 'Choose a connected Slack workspace and sender.',
  automations_no_phone: 'Choose a phone to send from.',
  automations_test_refused: 'You can’t send a test from this sender.',
  automations_already_run: 'Already run for this schedule.',
  automations_review_changed: 'Review expired or schedule changed. Review again.',
  automations_queue_failed: 'Couldn’t queue messages. Review again.',
  automations_incomplete: 'Next week’s schedule is unpublished or empty.',
  connection_required: 'Amazon is not connected.',
  schedules_off: 'Schedules is off for this DSP.',
  invalid_input: 'Check the message, time and delivery settings.',
});

export const automationsUrl = '/api/dsp/automations';
/** The DSP's automations, and the templates one is made from. */
export const useAutomations = () => useData<AutomationsOverview>(automationsUrl);
const previewUrl = `${automationsUrl}/preview`;
/** Only show recipients and wording for the current schedule choices. */
export const usePreview = (
  message: string,
  backups: boolean,
  template: string,
  names: boolean,
  daysOff: boolean,
  sendAt: string,
  weekday: number,
  id = '',
) =>
  useData<Preview>(
    `${previewUrl}?${new URLSearchParams({ message, template, sendAt, weekday: String(weekday), id, names: names ? '1' : '0', daysOff: daysOff ? '1' : '0', backups: backups ? '1' : '0' })}`,
  );
export const useSample = (message: string) =>
  useData<{ example: string }>(`${previewUrl}?${new URLSearchParams({ message, sample: '1' })}`);

/** Reads `url`, and again each `every` milliseconds while `going` says it has more to come. */
function useGoing<T>(url: string, every: number, going: (data: T) => boolean) {
  const [active, setActive] = useState(false);
  const result = useCachedData<T>(url, active ? every : 0);
  const { data } = result;
  useEffect(() => setActive(data !== undefined && going(data)), [data, going]);
  return result;
}
const going = (run: Run) => run.status === 'reading' || run.pending > 0;
const anyGoing = ({ runs }: History) => runs.some(going);
const runGoing = ({ run }: RunDetails) => going(run);
const runsUrl = (id: string) => `${automationsUrl}/${encodeURIComponent(id)}/runs`;

/** The automation's latest runs, and how many each reached. */
export const useHistory = (id: string) => useGoing(runsUrl(id), 30_000, anyGoing);

/** The run `run` of the automation and each person it wrote to: nothing until there is one. */
export const useRun = (id: string, run: string | undefined) =>
  useGoing(run ? `${runsUrl(id)}/${encodeURIComponent(run)}` : '', 5_000, runGoing);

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

const runUrl = (id: string) => `${automationsUrl}/${encodeURIComponent(id)}`;
export const prepareRun = (id: string, signal: AbortSignal) =>
  call<{ ticket: string }>(`${runUrl(id)}/prepare`, {}, signal);
export const readRunReview = (id: string, ticket: string, signal: AbortSignal) =>
  call<RunReview | null>(
    `${runUrl(id)}/review?${new URLSearchParams({ ticket })}`,
    undefined,
    signal,
  );
export const confirmRun = (id: string, ticket: string, revision: string, selected: string[]) =>
  call<{ run: string }>(`${runUrl(id)}/run`, { ticket, revision, selected });

export const sendEmployeeTest = (
  test: Pick<AutomationInput, 'options' | 'message' | 'backups' | 'sendAt'> & {
    template: string;
    id: string;
    code: string;
    revision: string;
    request: string;
    source: string;
    channel: 'sms' | 'fallback' | 'slack';
  },
) => call(`${automationsUrl}/test/employee`, test);
