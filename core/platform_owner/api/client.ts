import { api, wordedApi } from '../../shell/frontend/runtime/api.js';
import { dataCache } from '../../shell/frontend/runtime/data-cache.js';
import { useCachedData, useData } from '../../shell/frontend/runtime/data-reads.js';
import type {
  AuditPage,
  DemoConversation,
  DemoReplied,
  DemoRequest,
  DemoStatus,
  DspBetaTesters,
  DspFeatureReport,
  DspFeatures,
  DspVisibility,
  MailMessage,
  PlatformDiagnostics,
  PlatformHealth,
  Visibility,
} from './index.js';
import type { DspProfile, DspSummary } from '../../accounts/api/index.js';
import type { Feature } from '../../tenancy/api/index.js';
import type { Job } from '../../collection/api/index.js';

// The platform owner's endpoints, as its dashboard calls them: DSPs, requests for a demo,
// Diagnostics and the audit log.

export const usePlatformDsps = (poll = 0) =>
  useCachedData<DspSummary[]>('/api/platform/dsps', poll);
const dspFeatures = (dspId: string) => `/api/platform/dsps/${dspId}/features`;
export const useDspFeatures = (dspId: string) =>
  useCachedData<DspFeatureReport>(dspFeatures(dspId));
/** Switches one feature and whatever depends on it; the answer lists every switch. */
export const setDspFeature = (dspId: string, feature: Feature, enabled: boolean) =>
  api<DspFeatures>(dspFeatures(dspId), { feature, enabled });
/** Shows a feature to the DSP's members, puts it in beta there, or hides it from them; it keeps
 * running either way. */
export const setDspVisibility = (dspId: string, feature: Feature, visibility: Visibility) =>
  api<DspVisibility>(`${dspFeatures(dspId)}/visibility`, { feature, visibility });
const betaTesters = (dspId: string) => `/api/platform/dsps/${dspId}/beta-testers`;
/** The DSP's people, its beta testers among them. */
export const useDspBetaTesters = (dspId: string) => useData<DspBetaTesters>(betaTesters(dspId));
export const addBetaTesters = (dspId: string, users: string[]) =>
  api<DspBetaTesters>(betaTesters(dspId), { users });
export const removeBetaTester = (dspId: string, user: string) =>
  api<DspBetaTesters>(`${betaTesters(dspId)}/${user}/remove`, {});
/** Hides the AI Support button from the DSP's members, or shows it to them again. */
export const showDspAiSupport = (dspId: string, shown: boolean) =>
  api<DspProfile>(`/api/platform/dsps/${dspId}/ai-support`, { shown });
const demoRequests = '/api/platform/demo-requests';
const newDemoRequests = `${demoRequests}/new`;
const demoConversation = (id: string) => `${demoRequests}/${id}/messages`;
/** Every request: one shown before and no longer among them was deleted. */
export const useDemoRequests = (poll = 0) => useCachedData<DemoRequest[]>(demoRequests, poll);
/** How many of them wait on the owner: still new, or answered since the owner last read them. */
export const useNewDemoRequests = (poll = 0) => useCachedData<number>(newDemoRequests, poll);
/**
 * What was written about a request since it came. `latest` is the last of it the list of requests
 * knows of: when that changes, there is more to read.
 */
export const useDemoConversation = (id: string, poll = 0, latest?: string) =>
  useCachedData<DemoConversation>(demoConversation(id), poll, latest);
/** Shows the sidebar's count as `all`, every request the server holds, makes it. */
export const countDemoRequests = (all: DemoRequest[]) =>
  dataCache.put(
    newDemoRequests,
    all.filter((request) => request.status === 'new' || request.unread).length,
  );
const shownDemoRequests = () => dataCache.peek(demoRequests).data as DemoRequest[] | undefined;
/** Shows `all` as every request, on the page and in the sidebar's count. */
function showDemoRequests(all: DemoRequest[]) {
  dataCache.put(demoRequests, all);
  countDemoRequests(all);
}
/**
 * Shows every request as the `answer` to a change holds them. One it's without, unless the change
 * `deleted` it, may have come since the answer was made: it stays until they're next read.
 */
function showAnswer(answer: DemoRequest[], deleted?: string) {
  const since = (shownDemoRequests() ?? []).filter(
    ({ id }) => id !== deleted && !answer.some((request) => request.id === id),
  );
  showDemoRequests([...answer, ...since].sort((a, b) => b.heardAt.localeCompare(a.heardAt)));
}
// The change under way, if any: the next waits for it.
let changing: Promise<void> = Promise.resolve();
/**
 * Makes a change to the requests, whose answer holds every request as the server now holds them.
 * Changes go one at a time, so each answer is newer than the last and none puts back what a later
 * change undid.
 */
function changeDemoRequests(change: () => Promise<void>) {
  const next = changing.catch(() => undefined).then(change);
  changing = next;
  return next;
}
const postDemoRequests = (path: string, body: object, deleted?: string) =>
  changeDemoRequests(async () =>
    showAnswer(await api<DemoRequest[]>(`${demoRequests}/${path}`, body), deleted),
  );
/** Says where the owner stands with a request. */
export const setDemoRequestStatus = (id: string, status: DemoStatus) =>
  postDemoRequests(`${id}/status`, { status });
/** Deletes a request, with everything it held. */
export const deleteDemoRequest = (id: string) => postDemoRequests(`${id}/delete`, {}, id);
/**
 * Says the owner has read a request's conversation as far as the answer `through`, the last the
 * page showed them. The page shows it read at once; the server's answer puts that right where
 * another has come since.
 */
export function readDemoRequest(id: string, through: string) {
  const all = shownDemoRequests();
  if (all)
    showDemoRequests(
      all.map((request) => (request.id === id ? { ...request, unread: false } : request)),
    );
  return postDemoRequests(`${id}/read`, { through });
}
const replying = wordedApi({ demo_reply_too_long: 'This reply is too long.' });
/** Emails whoever asked what the owner wrote, and keeps it in the request's conversation. */
export const replyToDemoRequest = (id: string, text: string) =>
  changeDemoRequests(async () => {
    const replied = await replying<DemoReplied>(`${demoRequests}/${id}/reply`, { text });
    showAnswer(replied.requests);
    dataCache.put(demoConversation(id), replied.conversation);
  });
export const usePlatformMail = (poll = 0) =>
  useCachedData<MailMessage[]>('/api/platform/mail', poll);
/** Gives a failed message a fresh set of attempts, or drops it. */
export const retryMail = (id: string) => api(`/api/platform/mail/${id}/retry`, {});
export const discardMail = (id: string) => api(`/api/platform/mail/${id}/discard`, {});
export const usePlatformJobs = (poll = 0) => useCachedData<Job[]>('/api/platform/jobs', poll);
export const usePlatformHealth = (poll = 0) =>
  useData<PlatformHealth>('/api/platform/health', poll);
const diagnostics = '/api/platform/diagnostics';
export const usePlatformDiagnostics = (poll = 0) => useData<PlatformDiagnostics>(diagnostics, poll);
export const loadTestDsp = () => api<PlatformDiagnostics>(diagnostics, {});
const audit = '/api/platform/audit';
export const useAuditPage = (query: URLSearchParams, limit: number) =>
  useData<AuditPage>(`${audit}?${query}&limit=${limit}`, 10000);
export const exportAudit = (query: URLSearchParams) =>
  api<AuditPage>(`${audit}/export`, Object.fromEntries(query));
