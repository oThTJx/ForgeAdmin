/**
 * Optimistic UI mirror of the session tenant binding.
 *
 * Authority lives on the session (`POST /admin/session/tenant`); this module
 * only caches the last selected tenant id for switcher display and does not
 * inject request headers.
 */

const STORAGE_KEY = "forge.admin.tenant";

function readStored(): string | undefined {
  try {
    const value = globalThis.localStorage?.getItem(STORAGE_KEY)?.trim();
    return value ? value : undefined;
  } catch {
    return undefined;
  }
}

let current: string | undefined = readStored();
const listeners = new Set<(value: string | undefined) => void>();

if (typeof window !== "undefined") {
  window.addEventListener("storage", (event) => {
    if (event.key !== STORAGE_KEY) return;
    const next = event.newValue?.trim() || undefined;
    if (next === current) return;
    current = next;
    for (const listener of listeners) listener(current);
  });
}

export function getAdminTenantContext(): string | undefined {
  return current;
}

export function setAdminTenantContext(value?: string | null): void {
  const next = value?.trim() || undefined;
  if (next === current) return;
  current = next;
  try {
    if (next) globalThis.localStorage?.setItem(STORAGE_KEY, next);
    else globalThis.localStorage?.removeItem(STORAGE_KEY);
  } catch {
    /* private mode / storage disabled: keep the in-memory value */
  }
  for (const listener of listeners) listener(current);
}

export function subscribeAdminTenantContext(
  listener: (value: string | undefined) => void,
): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}
