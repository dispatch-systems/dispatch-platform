import { reach } from '../../../core/shell/frontend/runtime/api.js';
import { picture } from '../../../core/shell/frontend/runtime/transfer.js';
import type { ConductSaved, ConductWriteup } from './index.js';
import { api, copyUrl, saveWriteup, writeupUrl } from './client.js';

export type Channel = 'Text message' | 'Email' | 'Slack';
export type Destination = { id: string; channel: Channel; label: string; sender: string };
export type Delivery = {
  revision: number;
  version: number;
  active: { destination: string; channel: Channel; viewed: string | null } | null;
  choices: Destination[];
  events: {
    seq: number;
    at: string;
    actor: string | null;
    action: string;
    channel: Channel | null;
    status?: string;
    comments: string | null;
    recipient?: string;
    sender?: string;
  }[];
};
export type Operation = 'send' | 'resend' | 'replace' | 'revoke' | 'paper';
const url = (id: string) => `${writeupUrl(id)}/electronic`;
export const delivery = (id: string, signal?: AbortSignal) =>
  api<Delivery>(url(id), undefined, signal);
export const send = (
  id: string,
  input: {
    request: string;
    action: Operation;
    version: number;
    revision: number;
    destination: string;
  },
) => saveWriteup(() => api<ConductSaved>(url(id), input));

export type Receipt = { receipt: string; expires: number };
export type Review = {
  session: string;
  notice: Pick<
    ConductWriteup,
    | 'personName'
    | 'writtenOn'
    | 'supervisorName'
    | 'tier'
    | 'finalKind'
    | 'suspension'
    | 'statement'
    | 'prior'
    | 'plan'
  >;
};
export type Ink = [number, number][][];
export const unlock = (link: string, pin: string) =>
  api<Review | Receipt>('/api/conduct/open', { link, pin });
export const respond = (
  session: string,
  response: {
    action: 'sign' | 'refuse';
    typed: string;
    strokes: Ink;
    comments: string;
    acknowledged: boolean;
    confirmed: boolean;
  },
) => api<Receipt>('/api/conduct/respond', { session, ...response });

export const completed = (id: string) => picture(copyUrl(id));
export async function employeePdf(access: { session: string } | { receipt: string }) {
  const result = await reach('receipt' in access ? '/api/conduct/copy' : '/api/conduct/original', {
    method: 'POST',
    credentials: 'omit',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(access),
  });
  if (!result.ok)
    throw new Error(
      result.status === 410 ? 'This session has expired.' : 'Could not open the document.',
    );
  return result.blob();
}
