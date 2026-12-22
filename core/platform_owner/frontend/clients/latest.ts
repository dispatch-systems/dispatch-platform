import type { DemoRequest } from '../../api/index.js';

/**
 * The line a request's row or card shows of it: the start of the last thing written, the owner's
 * own after "You:", or, before anything was, what they asked with.
 */
export const latest = (request: DemoRequest) =>
  request.latest
    ? // An answer that came with a file may say nothing.
      `${request.latest.mine ? 'You: ' : ''}${request.latest.text || 'Attachment'}`
    : request.message;
/** Whether a request waits on the owner: nobody has answered it, or its answer is unread. */
export const waits = (request: DemoRequest) => request.status === 'new' || request.unread;
