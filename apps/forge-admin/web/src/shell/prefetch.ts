import { componentPreloaders } from "../registry";

type ChunkLoader = () => Promise<unknown>;

export type Prefetcher = {
  /** Fire-and-forget warm (menu hover / focus). */
  prefetch: (key: string | null | undefined) => void;
  /** Awaitable warm so navigate can wait out the Suspense gap. */
  ensure: (key: string | null | undefined) => Promise<void>;
};

/** Deduplicated intent prefetch: one load per key, retried only after a failure. */
export function createPrefetcher(loaders: Record<string, ChunkLoader>): Prefetcher {
  const inflight = new Map<string, Promise<void>>();

  const ensure = (key: string | null | undefined): Promise<void> => {
    if (!key) return Promise.resolve();
    const load = loaders[key];
    if (!load) return Promise.resolve();
    const existing = inflight.get(key);
    if (existing) return existing;
    const pending = load()
      .then(() => undefined)
      .catch(() => {
        inflight.delete(key);
      });
    inflight.set(key, pending);
    return pending;
  };

  return {
    prefetch: (key) => {
      void ensure(key);
    },
    ensure,
  };
}

const componentPrefetch = createPrefetcher(componentPreloaders);

export const prefetchComponent = (key: string | null | undefined): void => {
  componentPrefetch.prefetch(key);
};

export const ensureComponent = (key: string | null | undefined): Promise<void> =>
  componentPrefetch.ensure(key);
