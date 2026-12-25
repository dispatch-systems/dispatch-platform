import { useCallback } from 'react';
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
/**
 * Every request. `heard` gets each list as it's read: newer than any shown before it, which the
 * answer to a change may not be. Give it the same function each time: another reads them again.
 */
export function useDemoRequests(poll: number, heard: (all: DemoRequest[]) => void) {
  const load = useCallback(
    async (signal: AbortSignal) => {
      const all = await api<DemoRequest[]>(demoRequests, undefined, signal);
      heard(all);
      return all;
    },
    [heard],
  );
  return useCachedData<DemoRequest[]>(demoRequests, poll, undefined, load);
}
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
/** Shows every request as the server now holds them, on the page and in the sidebar's count. */
function showDemoRequests(all: DemoRequest[]) {
  dataCache.put(demoRequests, all);
  countDemoRequests(all);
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
const postDemoRequests = (path: string, body: object) =>
  changeDemoRequests(async () =>
    showDemoRequests(await api<DemoRequest[]>(`${demoRequests}/${path}`, body)),
  );
/** Says where the owner stands with a request. */
export const setDemoRequestStatus = (id: string, status: DemoStatus) =>
  postDemoRequests(`${id}/status`, { status });
/** Deletes a request, with everything it held. */
export const deleteDemoRequest = (id: string) => postDemoRequests(`${id}/delete`, {});
/**
 * Says the owner has read a request's conversation as far as the answer `through`, the last the
 * page showed them. The page shows it read at once; the server's answer puts that right where
 * another has come since.
 */
export function readDemoRequest(id: string, through: string) {
  const all = dataCache.peek(demoRequests).data as DemoRequest[] | undefined;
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
    showDemoRequests(replied.requests);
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
