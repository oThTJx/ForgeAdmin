import { componentPreloaders } from "../registry";

type ChunkLoader = () => Promise<unknown>;

export type Prefetcher = {
  /** Fire-and-forget warm (menu hover / focus). */
  prefetch: (key: string | null | undefined) => void;
};

/** Deduplicated intent prefetch: one load per key, retried only after a failure. */
export function createPrefetcher(loaders: Record<string, ChunkLoader>): Prefetcher {
  const inflight = new Map<string, Promise<void>>();

  const prefetch = (key: string | null | undefined): void => {
    if (!key) return;
    const load = loaders[key];
    if (!load) return;
    const existing = inflight.get(key);
    if (existing) return;
    const pending = load()
      .then(() => undefined)
      .catch(() => {
        inflight.delete(key);
      });
    inflight.set(key, pending);
  };

  return { prefetch: (key) => void prefetch(key) };
}

const componentPrefetch = createPrefetcher(componentPreloaders);

export const prefetchComponent = (key: string | null | undefined): void => {
  componentPrefetch.prefetch(key);
};
