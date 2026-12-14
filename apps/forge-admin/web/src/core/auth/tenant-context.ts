/**
 * Platform-operator tenant context.
 *
 * The selected tenant is sent as `x-forge-admin-tenant` on every Admin request;
 * the server ignores it for non-wildcard actors. Kept outside React so the HTTP
 * client can read it without a provider.
 */

export const ADMIN_TENANT_HEADER = "x-forge-admin-tenant";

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

export function adminTenantHeaders(): Record<string, string> {
  return current ? { [ADMIN_TENANT_HEADER]: current } : {};
}
