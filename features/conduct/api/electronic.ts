import type { ConductWriteup } from './index.js';

export type Channel = 'Text message' | 'Email' | 'Slack';
export type Destination = {
  id: string;
  channel: Channel;
  label: string;
  sender: string;
  source: string;
  recipient: string;
};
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
