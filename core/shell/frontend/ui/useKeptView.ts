import { useState } from 'react';
import type { ViewOption } from './ViewSwitch.js';

/**
 * The view of `options` someone last chose for a page, kept in this browser under `key`, and
 * `first` until they choose one. Where the browser keeps nothing, the choice holds while the
 * page is open.
 */
export function useKeptView<T extends string>(
  key: string,
  options: readonly ViewOption<T>[],
  first: T,
): [T, (view: T) => void] {
  const [view, setView] = useState(() => {
    try {
      const kept = localStorage.getItem(key);
      return options.find(({ value }) => value === kept)?.value ?? first;
    } catch {
      return first;
    }
  });
  const choose = (next: T) => {
    setView(next);
    try {
      localStorage.setItem(key, next);
    } catch {
      // Not kept, it stays chosen while the page is open.
    }
  };
  return [view, choose];
}
