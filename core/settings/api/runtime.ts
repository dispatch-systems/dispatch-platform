import { z } from 'zod/mini';
import { text, type Replies } from '../../foundation/api/runtime.js';

// Loose objects keep the values, revision and owner-specific field descriptions as they came.
export const replies: Replies = (route, method) => {
  const read = method === 'GET';
  if (read ? route !== '/api/dsp/settings' : !route.startsWith('/api/dsp/settings/'))
    return undefined;

  const section = z.looseObject({ id: text, page: text });
  if (read)
    return z
      .looseObject({ pages: z.array(z.looseObject({ id: text })), sections: z.array(section) })
      .check(
        z.refine(
          ({ sections }) => new Set(sections.map((each) => each.id)).size === sections.length,
        ),
      );
  return z.union([z.looseObject({ section, reopen: z.boolean() }), z.object({ warning: text })]);
};
