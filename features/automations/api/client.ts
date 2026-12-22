import { useEffect, useState } from 'react';
import { wordedApi } from '../../../core/shell/frontend/runtime/api.js';
import { dataCache } from '../../../core/shell/frontend/runtime/data-cache.js';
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
import { automationsUrl } from './urls.js';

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

/**
 * The DSP's automations, and the templates one is made from. They show at once as they were
 * last read, and are `current` once read again for `editing`, the automation opened to edit.
 */
export function useAutomations(editing?: string) {
  // A key that changes has them read again, however lately they were: by a read of its own, as one
  // already on its way may hold them as they were before.
  const [opened, setOpened] = useState<{ id?: string; key: number }>({ key: 0 });
  useEffect(() => {
    if (editing) dataCache.invalidate((url) => url === automationsUrl);
    setOpened(({ key }) => ({ id: editing, key: editing ? key + 1 : key }));
  }, [editing]);
  const key = String(opened.key);
  const read = useCachedData<AutomationsOverview>(automationsUrl, 0, key);
  return { ...read, current: opened.id === editing && read.validatedKey === key };
}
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
const changing = new Map<string, Promise<void>>();
/**
 * Changes it, and shows it as it was saved wherever the DSP's automations are. Its changes go one
 * after another, so the last one asked for is the last saved and shown; one still waiting when
 * its DSP or account is left fails without being sent.
 */
function change(id: string, how: 'save' | 'switch', body: object) {
  const session = dataCache.session;
  const changed = (changing.get(id) ?? Promise.resolve()).then(async () => {
    if (session !== dataCache.session)
      throw new DOMException('The request could not be completed.', 'AbortError');
    await send(session, id, how, body);
  });
  changing.set(
    id,
    changed.catch(() => undefined),
  );
  return changed;
}
async function send(session: number, id: string, how: 'save' | 'switch', body: object) {
  const saved = await call<Automation>(`${automationsUrl}/${encodeURIComponent(id)}/${how}`, body);
  const held = dataCache.peek(automationsUrl).data as AutomationsOverview | undefined;
  if (held && session === dataCache.session)
    dataCache.put(automationsUrl, {
      ...held,
      automations: held.automations.map((each) => (each.id === saved.id ? saved : each)),
    });
}
export const saveAutomation = (id: string, input: AutomationInput) => change(id, 'save', input);
/** Turns it on or off alone: the rest stays as saved, which a list shown from memory may be behind. */
export const switchAutomation = (id: string, enabled: boolean) => change(id, 'switch', { enabled });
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
