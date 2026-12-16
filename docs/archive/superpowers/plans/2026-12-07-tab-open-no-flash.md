> **Historical.** Completed plan/spec. Paths and commands may be stale; current code and live docs win. Authority: `docs/STANDARDS.md`.

# Tab Open No-Flash Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** New admin tabs paint stable page chrome immediately, reuse session-cached list data when present, and stop replacing the whole pane with skeletons after the route chunk mounts.

**Architecture:** Add an in-memory LRU+TTL `resource-cache`, extend `useAsyncResource` with optional `cacheKey` (hydrate + silent refresh), migrate list pages off full-body `initialLoading` gates, wire CRUD list read/write/invalidate through the same cache, prefetch on navigate click, and clear the cache on logout.

**Tech Stack:** React 18, Ant Design Table/ProTable, Vitest + Testing Library, existing Vite aliases, no new dependencies.

**Spec:** `docs/superpowers/specs/2026-12-07-tab-open-no-flash-design.md` (v2)

## Review amendments (2026-12-07)

Critical review before Inline execution — apply these overrides wherever they conflict with earlier task text:

1. **Branch:** implement on `feat/tab-open-no-flash` (not `master`). Commits remain optional until the user asks.
2. **No `cacheTtlMs`:** only module `RESOURCE_CACHE_TTL_MS`; do not add per-call TTL to `useAsyncResource`.
3. **CRUD caching:** hydrate default query into `listRows`/`listTotal` on mount; always network in ProTable `request`; write cache on success; `invalidateResourceCache(resource.listPath)` before mutation reloads. Do **not** dual-return cache from `request` + background refetch.
4. **AI pages:** same chrome-stable contract as list pages — no `initialLoading ? <TableSkeleton/> : <Table/>`; use `loading={loading && !policy}` (or equivalent).
5. **Grep gate:** `rg "initialLoading \?"` and `rg "return <PageSkeleton"` under `src/pages` and `src/admin/modules` must be empty after Task 5–6. Hook files may still compute `initialLoading`.
6. **Prefetch:** also call `prefetchComponent` inside `tab-context` `openTab` when a `component_key` is known.
7. **ResourceListBody:** out of scope unless a migrated compact page regresses; parent pages must keep chrome mounted.
8. **Cache keys (post-review):** paginated `useAsyncResource` pages must embed `page`/`pageSize`/filter dims in `cacheKey`. Do not use a bare `*:list` key for paged loaders. Audit intentionally has **no** `cacheKey` (filter form resets on remount). Integrations payment panel key is `integrations:payment-events`. Tree CRUD writes `?tree=1` only when unfiltered.
9. **Follow-ups:** paged cacheKey unit tests; Integrations provider list via `useAsyncResource` (no FormRowsSkeleton swap); `ensureComponent` awaited before navigate to shrink Suspense flash.

## Global Constraints

- Vocabulary stays Module / Bundle / Profile / Seam / Contribution; no Extension worldview.
- Only touch `apps/forge-admin/web` product UI; no framework → apps edges; no second `web-*` or root `packages/`.
- Do **not** add React Query / SWR packages; keep a small in-memory cache.
- Do **not** persist list payloads to `localStorage` / IndexedDB.
- `PageSkeleton` remains valid **only** as `Suspense` fallback for unresolved `lazy()` chunks and as menu-boot placeholder in `TabKeepAlive` before tabs exist.
- After `Comp` mounts, pages must not early-return `PageSkeleton` or swap the entire `AdminPage` body for `TableSkeleton`.
- Default cache TTL: `60_000` ms; max entries: `32` (LRU eviction).
- Do not commit unless the user explicitly asks in-session; plan commit steps are optional checkpoints.
- Verify with: `pnpm -C apps/forge-admin/web exec vitest run <touched tests>`, `pnpm -C apps/forge-admin/web typecheck`, `pnpm -C apps/forge-admin/web lint` when practical.

## File map

| Path | Role |
|------|------|
| `src/shell/resource-cache.ts` | Session memory cache (read/write/invalidate/clear + LRU/TTL) |
| `src/shell/use-async-resource.ts` | Optional `cacheKey` hydrate + silent refresh + write-on-success |
| `src/forge-provider.ts` | `clearResourceCache()` on logout / 401 session clear |
| `src/layout/AdminLayout.tsx` | Prefetch component key on menu click (in addition to hover) |
| `src/layout/CommandPalette.tsx` | Prefetch before navigate when a menu item is chosen |
| `src/tab-context.tsx` | Prefetch on `openTab` |
| `src/pages/crud-page.tsx` | List cache write on success; hydrate `listRows` on mount; invalidate after mutations |
| `src/pages/sessions.tsx` (and peers) | Chrome-stable render; pass `cacheKey`; drop body ternary skeletons |
| `src/pages/dicts.tsx` | Remove `PageSkeleton` early return |
| `src/admin/modules/**` list pages | Same migration contract |
| `src/admin/modules/ai/useAiPolicy.ts` | Optional cache for policy payload |
| `tests/shell/resource-cache.test.ts` | Cache unit tests |
| `tests/shell/use-async-resource.test.tsx` | Extend for cache hydrate / silent refresh |
| `tests/pages/*.test.tsx` | Update if they assert skeleton gates |

---

### Task 1: `resource-cache` module

**Files:**
- Create: `apps/forge-admin/web/src/shell/resource-cache.ts`
- Test: `apps/forge-admin/web/tests/shell/resource-cache.test.ts`

**Interfaces:**
- Produces:
  - `RESOURCE_CACHE_TTL_MS = 60_000`
  - `RESOURCE_CACHE_MAX_ENTRIES = 32`
  - `readResourceCache<T>(key: string): { data: T; at: number } | null`
  - `writeResourceCache<T>(key: string, data: T): void`
  - `invalidateResourceCache(prefixOrKey: string): void` — deletes exact key and any key that starts with `prefixOrKey`
  - `clearResourceCache(): void`
  - `resourceCacheSize(): number` — test helper only (export ok)

- [ ] **Step 1: Write the failing test**

```ts
import { afterEach, describe, expect, it, vi } from "vitest";
import {
  clearResourceCache,
  invalidateResourceCache,
  readResourceCache,
  RESOURCE_CACHE_MAX_ENTRIES,
  RESOURCE_CACHE_TTL_MS,
  resourceCacheSize,
  writeResourceCache,
} from "../../src/shell/resource-cache";

describe("resource-cache", () => {
  afterEach(() => {
    clearResourceCache();
    vi.useRealTimers();
  });

  it("returns null for missing keys", () => {
    expect(readResourceCache("missing")).toBeNull();
  });

  it("round-trips values until TTL expires", () => {
    vi.useFakeTimers();
    writeResourceCache("sessions:list", { data: [{ id: "1" }] });
    expect(readResourceCache<{ data: { id: string }[] }>("sessions:list")?.data.data[0].id).toBe("1");

    vi.advanceTimersByTime(RESOURCE_CACHE_TTL_MS + 1);
    expect(readResourceCache("sessions:list")).toBeNull();
  });

  it("invalidates by exact key and by prefix", () => {
    writeResourceCache("admin/users?a=1", { data: [], total: 0 });
    writeResourceCache("admin/users?a=2", { data: [], total: 1 });
    writeResourceCache("sessions:list", { data: [] });

    invalidateResourceCache("admin/users");
    expect(readResourceCache("admin/users?a=1")).toBeNull();
    expect(readResourceCache("admin/users?a=2")).toBeNull();
    expect(readResourceCache("sessions:list")).not.toBeNull();

    invalidateResourceCache("sessions:list");
    expect(readResourceCache("sessions:list")).toBeNull();
  });

  it("evicts least-recently-used entries when over capacity", () => {
    for (let i = 0; i < RESOURCE_CACHE_MAX_ENTRIES; i += 1) {
      writeResourceCache(`k:${i}`, i);
    }
    // touch k:0 so it becomes most-recent
    expect(readResourceCache("k:0")?.data).toBe(0);
    writeResourceCache("k:overflow", "x");
    expect(resourceCacheSize()).toBe(RESOURCE_CACHE_MAX_ENTRIES);
    expect(readResourceCache("k:1")).toBeNull();
    expect(readResourceCache("k:0")?.data).toBe(0);
    expect(readResourceCache("k:overflow")?.data).toBe("x");
  });
});
```

- [ ] **Step 2: Run test to verify it fails**

Run: `pnpm -C apps/forge-admin/web exec vitest run tests/shell/resource-cache.test.ts`  
Expected: FAIL (module not found)

- [ ] **Step 3: Implement cache**

```ts
// apps/forge-admin/web/src/shell/resource-cache.ts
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

export function resourceCacheSize(): number {
  return store.size;
}
```

- [ ] **Step 4: Run test to verify it passes**

Run: `pnpm -C apps/forge-admin/web exec vitest run tests/shell/resource-cache.test.ts`  
Expected: PASS

- [ ] **Step 5: Commit (optional)**

```bash
git add apps/forge-admin/web/src/shell/resource-cache.ts apps/forge-admin/web/tests/shell/resource-cache.test.ts
git commit -m "$(cat <<'EOF'
feat(web): add session resource cache for tab reopen

EOF
)"
```

---

### Task 2: Extend `useAsyncResource` with cache hydrate

**Files:**
- Modify: `apps/forge-admin/web/src/shell/use-async-resource.ts`
- Modify: `apps/forge-admin/web/tests/shell/use-async-resource.test.tsx`

**Interfaces:**
- Consumes: `readResourceCache`, `writeResourceCache`, `RESOURCE_CACHE_TTL_MS` from Task 1
- Produces: handlers may include `cacheKey?: string` and `cacheTtlMs?: number` (ttl reserved for future; write always uses module TTL unless tests need injection — keep write on module TTL only to avoid dual clocks)
- `initialLoading` is true only when there is no usable data yet and the first non-silent request is in flight

- [ ] **Step 1: Extend tests**

Append to `tests/shell/use-async-resource.test.tsx`:

```tsx
import { clearResourceCache, writeResourceCache } from "../../src/shell/resource-cache";

// inside describe, add afterEach clearResourceCache()

it("hydrates from cacheKey and silently refreshes", async () => {
  writeResourceCache("demo:list", { value: 9 });
  const load = vi.fn().mockResolvedValue({ value: 10 });
  const { result } = renderHook(() =>
    useAsyncResource(load, { value: 0 }, { cacheKey: "demo:list" }),
  );

  expect(result.current.data.value).toBe(9);
  expect(result.current.initialLoading).toBe(false);
  await waitFor(() => expect(result.current.data.value).toBe(10));
  expect(load).toHaveBeenCalled();
});

it("writes successful loads into the cache", async () => {
  const load = vi.fn().mockResolvedValue({ value: 3 });
  const { result } = renderHook(() =>
    useAsyncResource(load, { value: 0 }, { cacheKey: "demo:write" }),
  );
  await waitFor(() => expect(result.current.data.value).toBe(3));

  const { result: second } = renderHook(() =>
    useAsyncResource(vi.fn().mockResolvedValue({ value: 4 }), { value: 0 }, {
      cacheKey: "demo:write",
    }),
  );
  expect(second.current.data.value).toBe(3);
});
```

- [ ] **Step 2: Run tests to verify new cases fail**

Run: `pnpm -C apps/forge-admin/web exec vitest run tests/shell/use-async-resource.test.tsx`  
Expected: FAIL on hydrate / write assertions

- [ ] **Step 3: Implement extension**

Replace `use-async-resource.ts` with:

```ts
import { useCallback, useEffect, useRef, useState } from "react";
import { readResourceCache, writeResourceCache } from "./resource-cache";

export type AsyncResource<T> = {
  data: T;
  loading: boolean;
  initialLoading: boolean;
  error: string | null;
  reload: (options?: { silent?: boolean }) => Promise<void>;
};

export function useAsyncResource<T>(
  load: () => Promise<T>,
  initial: T,
  handlers?: {
    onError?: (message: string) => void;
    onSuccess?: (data: T) => void;
    cacheKey?: string;
  },
): AsyncResource<T> {
  const cacheKey = handlers?.cacheKey;
  const cached = cacheKey ? readResourceCache<T>(cacheKey) : null;
  const [data, setData] = useState<T>(() => (cached ? cached.data : initial));
  const [loading, setLoading] = useState(() => !cached);
  const [error, setError] = useState<string | null>(null);
  const loaded = useRef(Boolean(cached));
  const requestSeq = useRef(0);
  const latestHandlers = useRef(handlers);
  latestHandlers.current = handlers;

  const reload = useCallback(
    async (options?: { silent?: boolean }) => {
      const silent = options?.silent ?? false;
      const seq = ++requestSeq.current;
      if (!silent) setLoading(true);
      try {
        const next = await load();
        if (seq !== requestSeq.current) return;
        setData(next);
        setError(null);
        loaded.current = true;
        const key = latestHandlers.current?.cacheKey;
        if (key) writeResourceCache(key, next);
        latestHandlers.current?.onSuccess?.(next);
      } catch (reason) {
        if (seq !== requestSeq.current) return;
        const text = reason instanceof Error ? reason.message : String(reason);
        setError(text);
        if (!silent) latestHandlers.current?.onError?.(text);
      } finally {
        if (seq === requestSeq.current && !silent) setLoading(false);
      }
    },
    [load],
  );

  useEffect(() => {
    const key = latestHandlers.current?.cacheKey;
    const hit = key ? readResourceCache<T>(key) : null;
    if (hit) {
      setData(hit.data);
      loaded.current = true;
      setLoading(false);
      void reload({ silent: true });
      return () => {
        requestSeq.current += 1;
      };
    }
    void reload();
    return () => {
      requestSeq.current += 1;
    };
  }, [reload]);

  return {
    data,
    loading,
    initialLoading: !loaded.current && !error,
    error,
    reload,
  };
}
```

- [ ] **Step 4: Run tests to verify they pass**

Run: `pnpm -C apps/forge-admin/web exec vitest run tests/shell/use-async-resource.test.tsx`  
Expected: PASS (including prior cases)

- [ ] **Step 5: Commit (optional)**

```bash
git add apps/forge-admin/web/src/shell/use-async-resource.ts apps/forge-admin/web/tests/shell/use-async-resource.test.tsx
git commit -m "$(cat <<'EOF'
feat(web): hydrate useAsyncResource from session cache

EOF
)"
```

---

### Task 3: Clear cache on logout / session drop

**Files:**
- Modify: `apps/forge-admin/web/src/forge-provider.ts`

**Interfaces:**
- Consumes: `clearResourceCache()`
- Call it wherever `clearSessionHint()` runs for logout / failed check / 401 handling in this file

- [ ] **Step 1: Wire clear**

In `forge-provider.ts`:

```ts
import { clearResourceCache } from "./shell/resource-cache";
```

In `logout`, after `clearSessionHint()`:

```ts
clearResourceCache();
```

In `check` catch and `onError` 401 branches, after `clearSessionHint()`:

```ts
clearResourceCache();
```

- [ ] **Step 2: Typecheck**

Run: `pnpm -C apps/forge-admin/web typecheck`  
Expected: PASS

- [ ] **Step 3: Commit (optional)**

```bash
git add apps/forge-admin/web/src/forge-provider.ts
git commit -m "$(cat <<'EOF'
fix(web): clear resource cache when the session ends

EOF
)"
```

---

### Task 4: Prefetch on navigate click

**Files:**
- Modify: `apps/forge-admin/web/src/layout/AdminLayout.tsx`
- Modify: `apps/forge-admin/web/src/layout/CommandPalette.tsx`
- Modify: `apps/forge-admin/web/src/tab-context.tsx`

**Interfaces:**
- Consumes: existing `prefetchComponent` / `preload` helpers

- [ ] **Step 1: Menu click prefetch**

In `AdminLayout` `menuItemRender` `onClick`, before `navigate(item.path)`:

```ts
preload(item.path);
```

(`preload` already maps path → componentKey → `prefetchComponent`.)

- [ ] **Step 2: Command palette prefetch**

In the menu `run` closure, before `navigate(item.path)`:

```ts
import { prefetchComponent } from "../shell/prefetch";
// …
prefetchComponent(item.componentKey);
navigate(item.path);
```

Profile entry: `prefetchComponent("profile")` before `navigate("/profile")`.

- [ ] **Step 3: `openTab` prefetch**

In `tab-context.tsx` `openTab`, after resolving the tab (when `component_key` is known), call `prefetchComponent(tab.component_key)` before `navigate(path)`.

- [ ] **Step 4: Typecheck**

Run: `pnpm -C apps/forge-admin/web typecheck`  
Expected: PASS

- [ ] **Step 5: Commit (optional)**

```bash
git add apps/forge-admin/web/src/layout/AdminLayout.tsx apps/forge-admin/web/src/layout/CommandPalette.tsx apps/forge-admin/web/src/tab-context.tsx
git commit -m "$(cat <<'EOF'
perf(web): prefetch route chunks on navigate intent

EOF
)"
```

---

### Task 5: Migrate `useAsyncResource` list pages to chrome-stable + cacheKey

**Files:**
- Modify (at minimum):
  - `apps/forge-admin/web/src/pages/sessions.tsx`
  - `apps/forge-admin/web/src/pages/members.tsx`
  - `apps/forge-admin/web/src/pages/audit.tsx`
  - `apps/forge-admin/web/src/pages/files.tsx`
  - `apps/forge-admin/web/src/pages/jobs.tsx`
  - `apps/forge-admin/web/src/pages/dicts.tsx`
  - `apps/forge-admin/web/src/pages/server-monitor.tsx`
  - `apps/forge-admin/web/src/admin/modules/messaging/inbox.tsx`
  - `apps/forge-admin/web/src/admin/modules/messaging/deliveries.tsx`
  - `apps/forge-admin/web/src/admin/modules/messaging/campaigns.tsx`
  - `apps/forge-admin/web/src/admin/modules/runs/RunsPage.tsx`
  - `apps/forge-admin/web/src/admin/modules/integrations/IntegrationsPage.tsx`
- Modify tests that assert full-body skeletons for these pages if any fail

**Interfaces:**
- Each page passes a stable `cacheKey` string (examples below)
- Render contract from spec §6

**Cache keys (use exactly):**

| Page | cacheKey |
|------|----------|
| sessions | `sessions:list` |
| members | `members:list` |
| audit | `audit:list` |
| files | `files:list` |
| jobs | `jobs:list` |
| dicts | `dicts:list` |
| server-monitor | `monitor:server` |
| inbox | `messaging:inbox` |
| deliveries | `messaging:deliveries` |
| campaigns | `messaging:campaigns` |
| runs | `runs:list` |
| integrations providers table | `integrations:providers` |

- [ ] **Step 1: Rewrite sessions as the template**

`sessions.tsx` body becomes:

```tsx
const resource = useAsyncResource(
  useCallback(() => adminApi.sessions(), []),
  { data: [] as SessionRow[] },
  { onError: (text) => message.error(text), cacheKey: "sessions:list" },
);
const rows = resource.data.data ?? [];
const hasRows = rows.length > 0;

return (
  <AdminPage title={…} subtitle={…} extra={…}>
    <div className="fa-card fa-table-card">
      <Table<SessionRow>
        className="fa-protable"
        rowKey="id"
        loading={resource.loading && !hasRows}
        dataSource={rows}
        pagination={false}
        /* columns unchanged */
      />
    </div>
  </AdminPage>
);
```

Remove the `resource.initialLoading ? <TableSkeleton/> : (…)` branch. Keep `TableSkeleton` import only if unused → delete import.

On kick success, keep `resource.reload()` (write path overwrites cache).

- [ ] **Step 2: Apply the same pattern to the other listed pages**

Rules per file:

1. Add `cacheKey` to `useAsyncResource` handlers.
2. Delete outer `initialLoading ? skeleton : content` ternary around the primary table/card.
3. Use `loading={resource.loading && !(rows?.length)}` (or equivalent `hasRows`).
4. Keep toolbar / filters mounted even while loading.
5. `dicts.tsx`: delete `if (resource.initialLoading) return <PageSkeleton …/>`.
6. `server-monitor.tsx`: keep metric cards chrome; do not replace the whole page with skeletons — local `MetricCardsSkeleton` only if there is **no** cached/current payload at all **inside** the metrics region is acceptable; prefer showing last numbers with `loading` on refresh.

- [ ] **Step 3: Grep gate (partial — AI pages finished in Task 6)**

Run from repo root:

```powershell
rg "initialLoading \?" apps/forge-admin/web/src/pages
rg "return <PageSkeleton" apps/forge-admin/web/src/pages apps/forge-admin/web/src/admin/modules
```

Expected: no matches under `src/pages`. AI module ternaries cleared in Task 6.

- [ ] **Step 4: Run related tests**

Run: `pnpm -C apps/forge-admin/web exec vitest run tests/pages tests/shell/use-async-resource.test.tsx`  
Expected: PASS (update assertions if a page test required `TableSkeleton` on first paint)

- [ ] **Step 5: Commit (optional)**

```bash
git add apps/forge-admin/web/src/pages apps/forge-admin/web/src/admin/modules apps/forge-admin/web/tests
git commit -m "$(cat <<'EOF'
fix(web): paint list chrome before first fetch and reuse cache

EOF
)"
```

---

### Task 6: AI policy pages — cache + local skeleton only

**Files:**
- Modify: `apps/forge-admin/web/src/admin/modules/ai/useAiPolicy.ts`
- Modify: `apps/forge-admin/web/src/admin/modules/ai/ProvidersPage.tsx`
- Modify: `apps/forge-admin/web/src/admin/modules/ai/ModelsPage.tsx`
- Modify: `apps/forge-admin/web/src/admin/modules/ai/RoutingPage.tsx`

**Interfaces:**
- Cache key: `ai:policy`
- On successful `reload` / saves that return fresh policy: `writeResourceCache("ai:policy", data)`
- On mount: read cache to seed `policy` if non-null
- `initialLoading` stays `policy === null && loading` (no cache and no data)
- Pages: always render tables; `loading={loading && policy == null}` (or `!policy`) for first cold load; never `initialLoading ? <TableSkeleton/> : …`
- After save helpers succeed, cache already updated via reload/write

- [ ] **Step 1: Seed `useAiPolicy` from cache**

```ts
import {
  readResourceCache,
  writeResourceCache,
  invalidateResourceCache,
} from "@/shell/resource-cache";

const POLICY_KEY = "ai:policy";

// useState initializer:
const [policy, setPolicy] = useState<AiPolicy | null>(
  () => readResourceCache<AiPolicy>(POLICY_KEY)?.data ?? null,
);
const [loading, setLoading] = useState(() => readResourceCache<AiPolicy>(POLICY_KEY) == null);

// in reload success:
writeResourceCache(POLICY_KEY, data as AiPolicy);

// reset() should invalidateResourceCache(POLICY_KEY)
```

When cache hit on mount, `initialLoading` is false (`policy !== null`); still `reload()` to refresh (may set `loading` true — tables keep showing stale policy).

- [ ] **Step 2: Remove table-card skeleton ternaries on Providers/Models/Routing**

Replace `initialLoading ? <TableSkeleton/> : <Table …/>` with a single `<Table loading={loading && !policy} …/>` (data from policy). Delete unused `TableSkeleton` imports.

- [ ] **Step 3: Grep gate**

```powershell
rg "initialLoading \?" apps/forge-admin/web/src/pages apps/forge-admin/web/src/admin/modules
```

Expected: no matches.

- [ ] **Step 4: Typecheck**

Run: `pnpm -C apps/forge-admin/web typecheck`  
Expected: PASS

- [ ] **Step 5: Commit (optional)**

```bash
git add apps/forge-admin/web/src/admin/modules/ai
git commit -m "$(cat <<'EOF'
fix(web): reuse cached AI policy across tab remounts

EOF
)"
```

---

### Task 7: CRUD list cache hydrate + invalidate

**Files:**
- Modify: `apps/forge-admin/web/src/pages/crud-page.tsx`

**Interfaces:**
- Cache payload type: `{ data: Row[]; total: number }`
- Key: `` `${resource.listPath}${queryString}` `` using the same query string passed to `client.get` (tree uses `` `${resource.listPath}?_limit=200` `` plus a stable filter suffix if client-side filtered — for tree, key = `` `${resource.listPath}?tree=1` `` when unfiltered, or include keyword/filters JSON when present)
- On mount: if a cache entry exists for the **default** key (`` `${resource.listPath}` `` for paged default first page, or tree key), `setListRows` / `setListTotal` immediately
- After successful `request`, `writeResourceCache(key, { data, total })`
- After create/update/delete/batch/import success paths that call `reload()`, also `invalidateResourceCache(resource.listPath)` before reload so stale pages are not preferred over the in-flight fetch

Concrete helper inside `crud-page.tsx` (or tiny local function in same file):

```ts
function listCacheKey(listPath: string, query: string): string {
  return `${listPath}${query}`;
}
```

- [ ] **Step 1: Hydrate on mount**

After `resource` / `listPage` state declarations:

```ts
useEffect(() => {
  const defaultQuery = tree
    ? "?tree=1"
    : buildListQueryString({
        start: 0,
        limit: resource.pageSize,
        q: undefined,
        filters: { ...(fixedFilters ?? {}) },
      });
  const hit = readResourceCache<{ data: Row[]; total: number }>(
    listCacheKey(resource.listPath, tree ? "?tree=1" : defaultQuery),
  );
  if (!hit) return;
  setListRows(hit.data.data);
  setListTotal(hit.data.total);
}, [resource.listPath, resource.pageSize, tree, fixedFilters]);
```

(Import `readResourceCache`, `writeResourceCache`, `invalidateResourceCache`.)

- [ ] **Step 2: Write on successful request**

In both tree and paged success branches, after `setListRows`:

```ts
writeResourceCache(listCacheKey(resource.listPath, tree ? "?tree=1" : /* same query string used in GET */ queryText), {
  data: rowsOrBodyData,
  total: totalValue,
});
```

Use the exact query string variable already built for `client.get` (paged path already has `buildListQueryString(...)`; assign it to a `const queryText` before the GET).

- [ ] **Step 3: Invalidate on mutations**

Create a local:

```ts
const bustListCache = () => invalidateResourceCache(resource.listPath);
```

Call `bustListCache()` immediately before `actionRef.current?.reload()` on create/update/delete/batch/import success handlers.

- [ ] **Step 4: Typecheck**

Run: `pnpm -C apps/forge-admin/web typecheck`  
Expected: PASS

- [ ] **Step 5: Commit (optional)**

```bash
git add apps/forge-admin/web/src/pages/crud-page.tsx
git commit -m "$(cat <<'EOF'
feat(web): cache CRUD list pages for faster tab reopen

EOF
)"
```

---

### Task 8: Acceptance grep + manual checklist + FRONTENDS note

**Files:**
- Modify (optional one-liner): `docs/FRONTENDS.md`
- Verify only

- [ ] **Step 1: Spec acceptance grep**

```powershell
rg "initialLoading \?" apps/forge-admin/web/src/pages apps/forge-admin/web/src/admin/modules
rg "return <PageSkeleton" apps/forge-admin/web/src/pages
```

Expected: no page-level hits.

- [ ] **Step 2: Full web unit slice**

Run: `pnpm -C apps/forge-admin/web exec vitest run tests/shell tests/pages`  
Expected: PASS

- [ ] **Step 3: Manual checklist (operator)**

1. Open Sessions first time → chrome visible immediately; table loading only.
2. Close tab, reopen within 60s → previous rows flash in instantly, then refresh.
3. Switch between two open tabs → no flash.
4. Delete a row / kick session → reopen does not show deleted entity.
5. Logout → login → no previous user list.

- [ ] **Step 4: Docs note**

Add under frontend shell behavior in `docs/FRONTENDS.md`:

```md
- List tabs: chrome paints immediately; session memory cache (`resource-cache`) hydrates reopen within TTL; `PageSkeleton` is only for unresolved lazy chunks / menu boot.
```

- [ ] **Step 5: Commit (optional)**

```bash
git add docs/FRONTENDS.md
git commit -m "$(cat <<'EOF'
docs: note chrome-stable tab list loading

EOF
)"
```

---

## Spec coverage checklist

| Spec section | Task |
|--------------|------|
| §5.1 Chrome-stable rules | 5, 6 |
| §5.2 resource-cache API / TTL / logout clear | 1, 3 |
| §5.3 useAsyncResource cacheKey | 2 |
| §5.4 CRUD list cache | 7 |
| §5.5 Prefetch on click | 4 |
| §6 Page migration contract | 5, 6 |
| §7 Acceptance A1–A6 | 8 |
| §8 LRU / grep gate | 1, 5, 8 |
| §9 FRONTENDS note | 8 |

## Plan self-review

- No TBD placeholders.
- Signatures consistent: `cacheKey`, `clearResourceCache`, `invalidateResourceCache(prefixOrKey)`, TTL 60s, max 32.
- Suspense `PageSkeleton` in `TabKeepAlive` intentionally retained (spec §5.1.4 / non-goals).
