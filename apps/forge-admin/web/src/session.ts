import { api, clearApiInflight } from "./api";

/** Short TTL identity cache on top of GET in-flight coalescing. */
type Me = {
  id?: string;
  username?: string;
  permissions?: string[];
  [key: string]: unknown;
};

let cached: Me | null = null;
let cachedAt = 0;
const TTL_MS = 3_000;

export function invalidateMeCache() {
  cached = null;
  cachedAt = 0;
  clearApiInflight();
}

export async function fetchMe(): Promise<Me> {
  const now = Date.now();
  if (cached && now - cachedAt < TTL_MS) return cached;
  const me = await api<Me>("/auth/me");
  cached = me;
  cachedAt = Date.now();
  return me;
}
