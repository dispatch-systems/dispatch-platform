import { useEffect, useState } from 'react';
import type { useDocumentsFolder } from '../../api/client.js';
import { trails } from './browsing.js';

/**
 * What shows of `folder`, or of a search in it, while `reading` brings it: until it comes, the
 * last listing shown stays, under the folder's own path.
 */
export function useListing(
  folder: string | undefined,
  searching: boolean,
  reading: ReturnType<typeof useDocumentsFolder>,
) {
  const read = reading.data;
  const at = read ?? reading.stale;
  const coming = !read && !reading.error && Boolean(at);
  const path = read?.path ?? (folder ? (trails.get(folder) ?? at?.path ?? []) : []);
  const name = path.at(-1)?.name ?? read?.name ?? '';
  // What shows is a search's results while the last reading shown came from one.
  const [searchShown, setSearchShown] = useState(false);
  useEffect(() => {
    if (read) setSearchShown(searching);
  }, [read, searching]);
  useEffect(() => {
    if (!read || searching) return;
    read.path.forEach((_, index) =>
      trails.set(read.path[index]!.id, read.path.slice(0, index + 1)),
    );
    for (const item of read.items)
      if (item.kind === 'folder')
        trails.set(item.id, [...read.path, { id: item.id, name: item.name }]);
  }, [read, searching]);
  return { at, coming, path, name, showsSearch: read ? searching : searchShown };
}
