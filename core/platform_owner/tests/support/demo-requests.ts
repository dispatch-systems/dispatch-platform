import { createHmac } from 'node:crypto';
import type { ForwardableEmailMessage } from '@cloudflare/workers-types';
import worker from '../../../../services/cloudflare-mail/worker.js';
import type { Env } from '../../../../services/cloudflare-mail/worker-configuration.js';
import type { fixture } from '../../../shell/tests/support/support.js';

type Fixture = Awaited<ReturnType<typeof fixture>>;

/** The secret a fixture server checks the site's requests and the Worker's answers against
 * (`FIXTURE_SECRET`). */
const SECRET = 'fixture-demo-requests-secret-0123456789';
/** The token the platform sends mail through the Worker with, which signs no answer. */
export const MAIL_TOKEN = 'fixture-mail-worker-token-0123456789abc';

/** What a visitor fills in on the site's form, under the site's own ID for it, `id` at its end. */
export const asked = (id: string, fields: Record<string, string> = {}) => ({
  id: `0f8c6a52-submission-${id}`,
  name: 'Maria Alvarez',
  email: 'maria@northline.example',
  dsp: 'Northline Logistics',
  message: 'We run 42 routes and want to see Meal Breaks.',
  ...fields,
});

/**
 * Sends what a visitor asked as the site would: signed with `secret`, `at` seconds since 1970,
 * to the admin's address unless `headers` name another (`f.at`).
 */
export const fromSite = (
  f: Fixture,
  sent: unknown,
  {
    at = Math.floor(Date.now() / 1000),
    secret = SECRET,
    headers = {},
  }: { at?: number; secret?: string; headers?: Record<string, string> } = {},
) =>
  f.request('/demo-requests', sent, {
    'x-dispatch-timestamp': String(at),
    'x-dispatch-signature': `v1=${createHmac('sha256', secret)
      .update(`v1:${at}:${JSON.stringify(sent)}`)
      .digest('hex')}`,
    ...headers,
  });

/** Where a fixture server's replies come from (`FIXTURE_ADDRESS`), and who reads the rest. */
export const REPLIES = 'contact@dispatch.test';
export const INBOX = 'inbox@example.test';

/** An email as it arrives: `text` from whoever asked, under the ID `id`, with `headers` of its own. */
export const email = (text: string, id: string, headers: Record<string, string> = {}) =>
  [
    'From: Maria Alvarez <maria@northline.example>',
    'Subject: Re: Your Dispatch demo request',
    `Message-ID: <${id}@northline.example>`,
    ...Object.entries(headers).map(([name, value]) => `${name}: ${value}`),
    'Content-Type: text/plain; charset=utf-8',
    '',
    text,
  ].join('\r\n');

/**
 * Delivers `raw` to the address `to` as Cloudflare does: to the mail Worker, which passes an
 * answer on to the fixture's platform, signed with answers' secret or the one `bindings` give
 * the Worker in its place. Says who the Worker forwarded it to. With `forwardFails`, forwarding
 * it fails, as when the mail service can't.
 */
export async function delivered(
  f: Fixture,
  to: string,
  raw: string,
  {
    forwardFails = false,
    ...bindings
  }: { REPLIES_SECRET?: string | undefined; forwardFails?: boolean } = {},
) {
  const env = {
    DISPATCH_ENVIRONMENT: 'preview',
    DISPATCH_ORIGIN: 'https://admin.dispatch.test',
    MAIL_FROM: 'no-reply@dispatch.test',
    REPLIES_FROM: REPLIES,
    REPLIES_FORWARD_TO: INBOX,
    MAIL_TOKEN,
    REPLIES_SECRET: SECRET,
    ...bindings,
  } as Env;
  const forwarded: string[] = [];
  const message = {
    from: 'maria@northline.example',
    to,
    headers: new Headers(
      raw
        .split('\r\n\r\n')[0]!
        .split('\r\n')
        .map((line): [string, string] => {
          const named = line.indexOf(': ');
          return [line.slice(0, named), line.slice(named + 2)];
        }),
    ),
    raw: new Response(raw).body,
    rawSize: raw.length,
    forward: async (to: string) => {
      if (forwardFails) throw new Error('forwarding failed');
      forwarded.push(to);
    },
    setReject: () => undefined,
  } as unknown as ForwardableEmailMessage;
  // The Worker reaches the platform by its address, which a fixture's requests go to: its one
  // request is handed to the fixture, which makes its own the usual way.
  const reach = globalThis.fetch;
  globalThis.fetch = async (input, init) => {
    globalThis.fetch = reach;
    const answer = await f.request(
      new URL(String(input)).pathname,
      JSON.parse(String(init?.body)),
      Object.fromEntries(new Headers(init?.headers)),
    );
    return Response.json(answer.value, { status: answer.status });
  };
  try {
    await worker.email(message, env);
  } finally {
    globalThis.fetch = reach;
  }
  return forwarded;
}
