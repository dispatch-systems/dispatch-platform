import type { DemoRequest } from '../../api/index.js';

/**
 * The line a request's row or card shows of it: the start of the last thing written, the owner's
 * own after "You:", or, before anything was, what they asked with.
 */
export const latest = (request: DemoRequest) =>
  request.latest ? `${request.latest.mine ? 'You: ' : ''}${request.latest.text}` : request.message;
/** Whether a request waits on the owner: nobody has answered it, or its answer is unread. */
export const waits = (request: DemoRequest) => request.status === 'new' || request.unread;
