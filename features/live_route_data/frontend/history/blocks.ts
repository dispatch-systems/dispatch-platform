import { useCallback, useState } from 'react';
import { useData } from '../../../../core/shell/frontend/runtime/data-reads.js';
import { blockIds, fetchBlock, surveyPath } from '../../api/client.js';
import type { Block } from '../../api/history.js';

type Entry = { block: Block; bytes: number };
class Blocks {
  private readonly entries = new Map<number, Entry>();
  private bytes = 0;

  get(id: number) {
    return this.entries.get(id);
  }

  keep(id: number, entry: Entry) {
    this.bytes += entry.bytes - (this.entries.get(id)?.bytes ?? 0);
    this.entries.delete(id);
    this.entries.set(id, entry);
    for (const [key, oldest] of this.entries) {
      if (this.entries.size <= 16 && this.bytes <= 12_000_000) break;
      this.bytes -= oldest.bytes;
      this.entries.delete(key);
    }
  }

  clear() {
    this.entries.clear();
    this.bytes = 0;
  }
}

export function useBlocks(query: string, target?: number) {
  // Only a mounted owner map can reuse decoded tiles. Cancel superseded
  // reads, cap concurrency, and discard the cache on page exit or error.
  const [cache] = useState(() => new Blocks());
  const visible = useBlockRead(cache, query);
  // Resolve a chosen destination without moving the viewport to an interim
  // grid center. Share decoded blocks and let the visible window go first.
  const shortcut = useBlockRead(
    cache,
    target === undefined || visible.loading || visible.data?.has(target) ? '' : target,
  );
  return { ...visible, shortcut };
}

function useBlockRead(tiles: Blocks, query: string | number) {
  const path =
    typeof query === 'number'
      ? surveyPath + '?tile=' + query
      : query
        ? surveyPath + '?' + query
        : '';
  const load = useCallback(
    async (parent: AbortSignal) => {
      const pair = new AbortController();
      const signal = AbortSignal.any([parent, pair.signal]);
      try {
        const rows: [number][] =
          typeof query === 'number' ? [[query]] : await blockIds(path, signal);
        signal.throwIfAborted();
        const visible = new Map<number, Block>();
        const pending = rows.values();
        const worker = async () => {
          for (const [id] of pending) {
            const entry = tiles.get(id) ?? (await fetchBlock(id, signal));
            signal.throwIfAborted();
            visible.set(id, entry.block);
            tiles.keep(id, entry);
          }
        };
        await Promise.all([worker(), worker()]);
        return visible;
      } catch (error) {
        pair.abort();
        if (!parent.aborted) tiles.clear();
        throw error;
      }
    },
    [path, query, tiles],
  );
  return useData(path, -1, undefined, path, false, load);
}
