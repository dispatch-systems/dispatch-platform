import type { ForwardableEmailMessage } from '@cloudflare/workers-types';
import PostalMime from 'postal-mime';
import type { Env } from './worker-configuration.js';
import { timingSafeEqual } from 'node:crypto';

// Dispatch's mail, both ways. Out: what the platform posts to /send, from the one address every
// automated email comes from, or, for an owner's own message to someone outside, from the address
// replies are given (REPLIES_FROM), by the name of whoever wrote it. In: mail to that address,
// which Email Routing hands here. An answer to one of those messages was written to the address
// with a `+` and its request's token, and goes to the platform, signed with answers' own secret
// (REPLIES_SECRET), where the Worker has one. Every email, an answer the platform took as well,
// then goes on as it came to whoever reads the address (REPLIES_FORWARD_TO). MAIL_TOKEN only
// authorizes /send.

const reply = (status: number, value: object) =>
  Response.json(value, { status, headers: { 'Cache-Control': 'no-store' } });

/** The largest email read for an answer: the largest the mail service delivers. */
const MOST_RAW = 25 * 1024 * 1024;
/**
 * The most bytes of a message `/send` reads: the platform queues none longer
 * (`MESSAGE_MOST_BYTES` in `core/server/backend/mail/mod.rs`, which says what it holds).
 */
const MESSAGE_MOST_BYTES = 80 * 1024;
/** How many times an answer is offered to a platform that can't be reached or is failing. */
const TRIES = 3;
/** The most characters of an answer passed on. The platform keeps fewer. */
const MOST_TEXT = 50_000;

/** The token after the `+` in `address`, where it is the replies address with one. */
function tokenOf(address: unknown, replies: string | undefined) {
  if (typeof address !== 'string' || !replies) return undefined;
  const [local = '', domain = ''] = replies.toLowerCase().split('@');
  const written = address.toLowerCase();
  if (!written.startsWith(`${local}+`) || !written.endsWith(`@${domain}`)) return undefined;
  const token = written.slice(local.length + 1, -(domain.length + 1));
  return /^[a-z0-9]{1,64}$/.test(token) ? token : undefined;
}

/** An email's ID as a header names it. The platform holds a reply to the same form (`email_id`). */
const emailId = (value: unknown): value is string =>
  typeof value === 'string' && /^<[^\s<>]{1,900}>$/.test(value);

/** What an owner's own message goes by where its sender names none, as an older platform's. */
const SITE_NAME = 'DSPDispatch';

/**
 * A name a message is sent from: 1 to 100 characters on one line, with no control character. The
 * platform holds an owner's to the same (`sender_name`).
 */
const senderName = (value: unknown): value is string =>
  typeof value === 'string' &&
  value.length >= 1 &&
  value.length <= 100 &&
  !/[\p{Cc}\u2028\u2029]/u.test(value);

/**
 * What an owner's own message is sent with beyond an automated one's: who it comes from, at what
 * address, where an answer goes, and the email it answers. Nothing for a message that names no
 * address. Undefined, and the message isn't sent, when it names any address but the one for
 * replies, asks for an answer anywhere but that address with a token, or names a sender no name
 * is sent from; or when a message that names no address names a sender.
 */
function envelope(
  message: Record<string, unknown>,
  env: Env,
):
  | { from?: { name: string; email: string }; replyTo?: string; headers?: Record<string, string> }
  | undefined {
  if (message.from == null) return message.fromName == null ? {} : undefined;
  const answered = (message.headers ?? {}) as Record<string, unknown>;
  const named = Object.keys(answered);
  if (
    (message.fromName != null && !senderName(message.fromName)) ||
    message.from !== env.REPLIES_FROM ||
    tokenOf(message.replyTo, env.REPLIES_FROM) === undefined ||
    named.some((name) => name !== 'In-Reply-To' && name !== 'References') ||
    named.some((name) => !emailId(answered[name]))
  )
    return undefined;
  return {
    from: {
      name: (message.fromName as string | undefined) ?? SITE_NAME,
      email: message.from as string,
    },
    replyTo: message.replyTo as string,
    ...(named.length ? { headers: answered as Record<string, string> } : {}),
  };
}

/** Whether an email was written by a machine: an out-of-office or a list's, which is no answer. */
const automatic = (headers: { get(name: string): string | null }) =>
  (headers.get('auto-submitted') ?? 'no').trim().toLowerCase() !== 'no' ||
  headers.get('x-autoreply') !== null ||
  ['bulk', 'junk', 'list', 'auto_reply'].includes(
    (headers.get('precedence') ?? '').trim().toLowerCase(),
  );

/** An HTML email's words, for one that came with no plain text. */
const words = (html: string) =>
  html
    .replace(/<(style|script|head)\b[\s\S]*?<\/\1>/gi, '')
    .replace(/<br\s*\/?>|<\/(p|div|li|tr|h[1-6])>/gi, '\n')
    .replace(/<[^>]*>/g, '')
    .replace(/&nbsp;/g, ' ')
    .replace(/&lt;/g, '<')
    .replace(/&gt;/g, '>')
    .replace(/&quot;/g, '"')
    .replace(/&#39;/g, "'")
    .replace(/&amp;/g, '&');

/**
 * Whether the platform took `message` as an answer to the request `token` names: sent as JSON,
 * signed as the platform checks it, with the time in seconds and the hex HMAC-SHA256 of
 * `v1:<time>:<body>` under `secret`, answers' own, which the two share.
 */
async function passed(message: ForwardableEmailMessage, token: string, secret: string, env: Env) {
  try {
    const raw = await new Response(message.raw as unknown as ReadableStream).arrayBuffer();
    const email = await PostalMime.parse(raw);
    const text = (email.text ?? words(email.html ?? '')).trim().slice(0, MOST_TEXT);
    const attachments = Math.min(
      99,
      email.attachments.filter((file) => file.disposition !== 'inline').length,
    );
    // An answer says something, or came with a file.
    if (!text && !attachments) return false;
    const from = email.from && 'address' in email.from ? email.from.address : undefined;
    const hex = (bytes: ArrayBuffer) =>
      [...new Uint8Array(bytes)].map((byte) => byte.toString(16).padStart(2, '0')).join('');
    const body = JSON.stringify({
      token,
      from: from || message.from,
      text,
      // What the platform keeps it once by, however often it is offered: its own ID, or for an
      // email without one, a digest of the email.
      key: email.messageId || `sha256:${hex(await crypto.subtle.digest('SHA-256', raw))}`,
      messageId: email.messageId || null,
      attachments,
    });
    const at = Math.floor(Date.now() / 1000);
    const encode = (value: string) => new TextEncoder().encode(value);
    const key = await crypto.subtle.importKey(
      'raw',
      encode(secret),
      { name: 'HMAC', hash: 'SHA-256' },
      false,
      ['sign'],
    );
    const signature = hex(await crypto.subtle.sign('HMAC', key, encode(`v1:${at}:${body}`)));
    const offer = () =>
      fetch(`${env.DISPATCH_ORIGIN}/demo-replies`, {
        method: 'POST',
        headers: {
          'content-type': 'application/json',
          'x-dispatch-timestamp': String(at),
          'x-dispatch-signature': `v1=${signature}`,
        },
        body,
        signal: AbortSignal.timeout(10_000),
      }).then(
        (answer) => answer.status,
        () => 0,
      );
    for (let tried = 1; ; tried++) {
      const status = await offer();
      if (status >= 200 && status < 300) return true;
      // Refused, it isn't one the platform keeps. Unreachable or failing, it may yet take it: an
      // answer it has kept already, whose word of that was lost, it keeps once.
      if ((status >= 400 && status < 500) || tried === TRIES) return false;
      await new Promise((waited) => setTimeout(waited, tried * 1000));
    }
  } catch {
    return false;
  }
}

export default {
  async fetch(request: Request, env: Env): Promise<Response> {
    if (request.method !== 'POST' || new URL(request.url).pathname !== '/send')
      return reply(404, { error: 'not_found' });
    const expected = new TextEncoder().encode(`Bearer ${env.MAIL_TOKEN}`);
    const actual = new TextEncoder().encode(request.headers.get('authorization') ?? '');
    if (!env.MAIL_TOKEN || actual.length !== expected.length || !timingSafeEqual(actual, expected))
      return reply(401, { error: 'unauthorized' });
    if (!request.headers.get('content-type')?.startsWith('application/json'))
      return reply(415, { error: 'json_required' });
    // Bound the stream itself; Content-Length can be absent or untrustworthy.
    const reader = request.body?.getReader();
    if (!reader) return reply(400, { error: 'invalid_message' });
    let body = '';
    let size = 0;
    const decoder = new TextDecoder();
    while (true) {
      const { done, value } = await reader.read();
      if (done) break;
      size += value.byteLength;
      if (size > MESSAGE_MOST_BYTES) {
        await reader.cancel();
        return reply(413, { error: 'message_too_large' });
      }
      body += decoder.decode(value, { stream: true });
    }
    body += decoder.decode();
    let message;
    try {
      message = JSON.parse(body);
    } catch {
      return reply(400, { error: 'invalid_message' });
    }
    if (
      !message ||
      message.environment !== env.DISPATCH_ENVIRONMENT ||
      message.origin !== env.DISPATCH_ORIGIN
    )
      return reply(403, { error: 'email_environment_mismatch' });
    if (
      typeof message.to !== 'string' ||
      message.to.length > 254 ||
      !/^[^\s<>@,;]+@[^\s<>@,;]+\.[^\s<>@,;]+$/.test(message.to) ||
      typeof message.subject !== 'string' ||
      !message.subject ||
      message.subject.length > 200 ||
      /[\r\n]/.test(message.subject) ||
      typeof message.text !== 'string' ||
      !message.text ||
      (message.html != null && typeof message.html !== 'string') ||
      (env.DISPATCH_ENVIRONMENT === 'preview' && !message.subject.startsWith('[Dispatch Dev] '))
    )
      return reply(400, { error: 'invalid_message' });
    const own = envelope(message, env);
    if (!own) return reply(400, { error: 'invalid_message' });
    try {
      const result = await env.EMAIL.send({
        ...own,
        // An owner's own message comes from whoever wrote it, at the product by the name its
        // site goes by. On an automated email, the name keeps "no-reply@" from being all a
        // reader sees.
        from: own.from ?? { name: 'Dispatch', email: env.MAIL_FROM },
        to: message.to,
        subject: message.subject,
        text: message.text,
        ...(message.html ? { html: message.html } : {}),
      });
      if (!result.messageId) return reply(502, { error: 'email_delivery_failed' });
      return reply(200, { ok: true });
    } catch {
      // Never log addresses, tokens, or message bodies.
      console.error(
        JSON.stringify({ event: 'email_delivery_failed', environment: env.DISPATCH_ENVIRONMENT }),
      );
      return reply(502, { error: 'email_delivery_failed' });
    }
  },
  /**
   * Offers an answer to the platform, then forwards every email as it came, files and all, to
   * whoever reads the address. The forward is the only whole copy of any email, an answer's
   * too, whose files the platform doesn't keep: one that fails fails the email's delivery, so
   * its sender learns of it, and an answer sent again is kept once. With no one to forward to,
   * an answer the platform took is done and any other email is rejected.
   */
  async email(message: ForwardableEmailMessage, env: Env): Promise<void> {
    const token = tokenOf(message.to, env.REPLIES_FROM);
    // With no secret to sign one with, the Worker offers the platform no answer.
    const secret = env.REPLIES_SECRET;
    const answer = token && secret && message.rawSize <= MOST_RAW && !automatic(message.headers);
    const taken = answer ? await passed(message, token, secret, env) : false;
    if (!env.REPLIES_FORWARD_TO) {
      if (!taken) message.setReject('Address not in use');
      return;
    }
    await message.forward(env.REPLIES_FORWARD_TO);
  },
};
