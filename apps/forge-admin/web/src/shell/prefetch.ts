import { componentPreloaders } from "../registry";

type ChunkLoader = () => Promise<unknown>;

/** Deduplicated intent prefetch: one load per key, retried only after a failure. */
export function createPrefetcher(loaders: Record<string, ChunkLoader>) {
  const started = new Set<string>();
  return (key: string | null | undefined): void => {
    if (!key || started.has(key)) return;
    const load = loaders[key];
    if (!load) return;
    started.add(key);
    void load().catch(() => {
      started.delete(key);
    });
  };
}

export const prefetchComponent = createPrefetcher(componentPreloaders);
