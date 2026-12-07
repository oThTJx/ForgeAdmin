export const RESOURCE_CACHE_TTL_MS = 60_000;
export const RESOURCE_CACHE_MAX_ENTRIES = 32;

type Entry = { data: unknown; at: number };

const store = new Map<string, Entry>();

function touch(key: string, entry: Entry) {
  store.delete(key);
  store.set(key, entry);
}

export function readResourceCache<T>(key: string): { data: T; at: number } | null {
  const entry = store.get(key);
  if (!entry) return null;
  if (Date.now() - entry.at > RESOURCE_CACHE_TTL_MS) {
    store.delete(key);
    return null;
  }
  touch(key, entry);
  return { data: entry.data as T, at: entry.at };
}

export function writeResourceCache<T>(key: string, data: T): void {
  touch(key, { data, at: Date.now() });
  while (store.size > RESOURCE_CACHE_MAX_ENTRIES) {
    const oldest = store.keys().next().value as string | undefined;
    if (!oldest) break;
    store.delete(oldest);
  }
}

export function invalidateResourceCache(prefixOrKey: string): void {
  for (const key of [...store.keys()]) {
    if (key === prefixOrKey || key.startsWith(prefixOrKey)) {
      store.delete(key);
    }
  }
}

export function clearResourceCache(): void {
  store.clear();
}

/** Test helper — size of the in-memory map. */
export function resourceCacheSize(): number {
  return store.size;
}
