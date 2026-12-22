import { hashQuery, pushHashQuery } from '../../../core/shell/frontend/runtime/navigation.js';

/** What the page shows: its list, the templates, or one automation being made, changed or looked
 * back on. */
export type Showing =
  | { view: 'list' }
  | { view: 'templates' }
  | { view: 'new'; template: string }
  | { view: 'edit' | 'history'; id: string };

/** What the address asks the page to show. */
export function showing(query: URLSearchParams = hashQuery()): Showing {
  const [template, edit, history] = ['template', 'edit', 'history'].map((key) => query.get(key));
  if (query.has('new')) return { view: 'templates' };
  if (template) return { view: 'new', template };
  if (edit) return { view: 'edit', id: edit };
  if (history) return { view: 'history', id: history };
  return { view: 'list' };
}
/** Records what the page shows in the address, as a step Back returns from. */
export function show(next: Showing) {
  const query: Record<string, string> =
    next.view === 'templates'
      ? { new: '1' }
      : next.view === 'new'
        ? { template: next.template }
        : next.view === 'list'
          ? {}
          : { [next.view]: next.id };
  pushHashQuery(query);
}
