/**
 * Keyed hover store so moving the pointer across driver/stop rows or map dots
 * updates only the two affected items and the map overlay, never re-rendering
 * the board, lists or map component.
 */
export class HoverStore {
  private current: string | undefined;
  private keyed = new Map<string, Set<() => void>>();
  private listeners = new Set<(id?: string) => void>();

  get = () => this.current;

  set = (next?: string) => {
    const prev = this.current;
    if (prev === next) return;
    this.current = next;
    if (prev !== undefined) this.keyed.get(prev)?.forEach((fn) => fn());
    if (next !== undefined) this.keyed.get(next)?.forEach((fn) => fn());
    this.listeners.forEach((fn) => fn(next));
  };

  clear = (id: string) => {
    if (this.current === id) this.set(undefined);
  };

  subscribeKey = (id: string, listener: () => void) => {
    let set = this.keyed.get(id);
    if (!set) {
      set = new Set();
      this.keyed.set(id, set);
    }
    set.add(listener);
    return () => {
      set.delete(listener);
      if (!set.size) this.keyed.delete(id);
    };
  };

  subscribe = (listener: (id?: string) => void) => {
    this.listeners.add(listener);
    return () => {
      this.listeners.delete(listener);
    };
  };
}
