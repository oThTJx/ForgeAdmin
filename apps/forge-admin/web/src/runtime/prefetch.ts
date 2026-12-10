import { preloaderFor } from "@/runtime/registry-handle";

type ChunkLoader = () => Promise<unknown>;

export type Prefetcher = {
  /** Fire-and-forget warm (menu hover / focus). */
  prefetch: (key: string | null | undefined) => void;
};

type LoaderSource =
  | Record<string, ChunkLoader>
  | ((key: string) => ChunkLoader | undefined);

/** Deduplicated intent prefetch: one load per key, retried only after a failure. */
export function createPrefetcher(source: LoaderSource): Prefetcher {
  const resolve = typeof source === "function" ? source : (key: string) => source[key];
  const inflight = new Map<string, Promise<void>>();

  const prefetch = (key: string | null | undefined): void => {
    if (!key) return;
    const load = resolve(key);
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

const componentPrefetch = createPrefetcher((key) => preloaderFor(key));

export const prefetchComponent = (key: string | null | undefined): void => {
  componentPrefetch.prefetch(key);
};
