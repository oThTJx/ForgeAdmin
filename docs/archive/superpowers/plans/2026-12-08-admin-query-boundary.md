> **Historical.** Completed plan/spec. Paths and commands may be stale; current code and live docs win. Authority: `docs/STANDARDS.md`.

# Admin Query Boundary Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Standardize Admin page server reads on TanStack Query so open tabs never issue implicit requests while explicit refresh, pagination/filtering, and mutations remain fresh.

**Architecture:** Add a shared query-key/policy foundation and a cache-backed ProTable adapter, then migrate manual-effect and ProTable pages in risk order. Composite pages use independent queries so partial success remains visible.

**Tech Stack:** React 19, React Activity, TypeScript, TanStack Query 5, Refine 5, Ant Design ProTable, Vitest.

**Spec:** `docs/superpowers/specs/2026-12-08-admin-query-boundary-design.md`

## Global Constraints

- TanStack Query is the only page-resource cache; do not add a second memory cache.
- A page tab switch must not create an implicit request.
- Genuine remount with the same query key reuses cached data.
- Explicit refresh must invalidate/remove cache before reloading.
- Every response-changing input belongs in the query key.
- Page components must not call `client.get`, `adminApi.*`, or `authApi.me` reads from `useEffect`.
- Keep direct calls for login/captcha, signed uploads/downloads, AI chat, provider tests, and explicit command bodies.
- Preserve stale data during refresh and partial success on composite pages.
- Use `apply_patch` for source edits and preserve unrelated working-tree changes.
- Stage only files owned by the current task when committing.

## Review Focus

- A user clicks refresh but receives cached rows instead of a network read.
- A page/filter change reuses data from a different query identity.
- Activity resume and genuine remount are treated as the same lifecycle.
- One failed dashboard/profile resource hides successful sibling resources.
- A mutation invalidates too broadly and wipes unrelated open-page data.

---

### Task 1: Query Key and Policy Foundation

**Files:**

- Create: `apps/forge-admin/web/src/admin/query/keys.ts`
- Create: `apps/forge-admin/web/src/admin/query/policies.ts`
- Test: `apps/forge-admin/web/tests/admin/query-foundation.test.ts`

**Interfaces:**

- Produces: `adminQueryKeys.dashboard.stats()`, `monitor()`, `ready()`
- Produces: `adminQueryKeys.profile.identity()`, `depts()`, `roles()`, `security()`, `mfa()`, `apiKeys()`
- Produces: `adminQueryKeys.mcp.tools()`, `audit()`
- Produces: `adminQueryKeys.kb.status()`, `search(q, audience)`
- Produces: `adminQueryKeys.messaging.channels()`, `suppressions()`
- Produces: `adminQueryKeys.permissions.codes()`
- Produces: `adminQueryKeys.members.list` and `adminQueryKeys.loginLogs.list`
  as ProTable key prefixes
- Produces: `queryPolicy.reference`, `queryPolicy.page`, `queryPolicy.live`

- [ ] **Step 1: Write the failing query-key test**

Create `tests/admin/query-foundation.test.ts` with assertions:

```ts
expect(adminQueryKeys.kb.search("pricing", "operator"))
  .not.toEqual(adminQueryKeys.kb.search("pricing", "customer"));
expect(adminQueryKeys.kb.search("pricing", "operator"))
  .toEqual(adminQueryKeys.kb.search("pricing", "operator"));
expect(adminQueryKeys.permissions.codes()[0]).toBe("admin");
```

- [ ] **Step 2: Run the test to verify it fails**

Run: `npm test -- --run tests/admin/query-foundation.test.ts`

Expected: FAIL because `src/admin/query/keys.ts` does not exist.

- [ ] **Step 3: Implement typed key factories and policies**

Create readonly `as const` factories with stable key order. Define:

```ts
export const queryPolicy = {
  reference: { staleTime: 5 * 60_000, gcTime: Infinity, refetchOnMount: false },
  page: { staleTime: 30_000, gcTime: Infinity, refetchOnMount: false },
  live: { gcTime: Infinity, refetchOnMount: false },
} as const;
```

- [ ] **Step 4: Run the test to verify it passes**

Run: `npm test -- --run tests/admin/query-foundation.test.ts`

Expected: PASS.

- [ ] **Step 5: Commit**

```powershell
git add apps/forge-admin/web/src/admin/query/keys.ts apps/forge-admin/web/src/admin/query/policies.ts apps/forge-admin/web/tests/admin/query-foundation.test.ts
git commit -m "feat(admin): add query key and policy foundation"
```

---

### Task 2: Shared ProTable Cache and Members Migration

**Files:**

- Create: `apps/forge-admin/web/src/admin/query/pro-table.ts`
- Test: `apps/forge-admin/web/tests/admin/pro-table-query.test.tsx`
- Modify: `apps/forge-admin/web/src/pages/members.tsx`
- Delete: `apps/forge-admin/web/src/pages/members/member-list-cache.ts`
- Modify: `apps/forge-admin/web/tests/pages/members.test.tsx`

**Interfaces:**

- Consumes: `queryPolicy.page`
- Produces: `useProTableCache<TParams, TInput, TRow>({ keyPrefix, selectInput, load })`
- Return: `{ request(params: TParams): Promise<{ data: TRow[]; total: number }>; clearForReload(): void }`

- [ ] **Step 1: Write the failing adapter test**

Use a real `QueryClient`, call `request` twice with the same params, expect the loader once. Change one input and expect the loader twice. Call `clearForReload`, call the same request, and expect the loader three times.

- [ ] **Step 2: Run the adapter test to verify it fails**

Run: `npm test -- --run tests/admin/pro-table-query.test.tsx`

Expected: FAIL because `useProTableCache` does not exist.

- [ ] **Step 3: Implement `useProTableCache` and migrate members**

The adapter must build `[...keyPrefix, input]`, read `getQueryData`, use `fetchQuery` on a miss with the page policy, and remove the prefix in `clearForReload`. Members must use the adapter and keep its ProTable `reload` option wired to clear cache before `actionRef.current.reload()`.

- [ ] **Step 4: Run focused tests**

Run: `npm test -- --run tests/admin/pro-table-query.test.tsx tests/pages/members.test.tsx`

Expected: PASS; same query does not request twice, invalidated query requests again.

- [ ] **Step 5: Commit**

```powershell
git add apps/forge-admin/web/src/admin/query/pro-table.ts apps/forge-admin/web/tests/admin/pro-table-query.test.tsx apps/forge-admin/web/src/pages/members.tsx apps/forge-admin/web/tests/pages/members.test.tsx
git add -u apps/forge-admin/web/src/pages/members/member-list-cache.ts
git commit -m "refactor(admin): share pro-table query cache"
```

---

### Task 3: Login Logs Migration

**Files:**

- Modify: `apps/forge-admin/web/src/pages/login-logs.tsx`
- Create: `apps/forge-admin/web/tests/pages/login-logs.test.tsx`

**Interfaces:**

- Consumes: `adminQueryKeys.loginLogs.list`
- Consumes: `useProTableCache`

- [ ] **Step 1: Add failing login-log behavior tests**

Assert that:

```ts
expect(adminApi.loginLogs).toHaveBeenCalledTimes(1);
// page input change
expect(adminApi.loginLogs).toHaveBeenLastCalledWith(
  expect.objectContaining({ start: 20, limit: 20 }),
);
```

Also cover Activity hide/show: the initial query remains at one call.

- [ ] **Step 2: Run the test to verify it fails**

Run: `npm test -- --run tests/pages/login-logs.test.tsx`

Expected: Activity restore currently issues a second request.

- [ ] **Step 3: Migrate login logs to the shared adapter**

Add `adminQueryKeys.loginLogs.list` in the key factory. Replace direct `adminApi.loginLogs` in ProTable `request` with the adapter. Wire ProTable `options.reload` to clear cache before reload and preserve the existing error state.

- [ ] **Step 4: Run the focused test**

Run: `npm test -- --run tests/pages/login-logs.test.tsx`

Expected: PASS.

- [ ] **Step 5: Commit**

```powershell
git add apps/forge-admin/web/src/admin/query/keys.ts apps/forge-admin/web/src/pages/login-logs.tsx apps/forge-admin/web/tests/pages/login-logs.test.tsx
git commit -m "refactor(admin): cache login log pages"
```

---

### Task 4: Dashboard Composite Queries

**Files:**

- Modify: `apps/forge-admin/web/src/pages/dashboard.tsx`
- Modify: `apps/forge-admin/web/tests/pages/dashboard-page.test.tsx`

**Interfaces:**

- Consumes: `adminQueryKeys.dashboard.stats()`, `monitor()`, `ready()`
- Consumes: `queryPolicy.page`, `queryPolicy.live`

- [ ] **Step 1: Add failing composite-state tests**

Add tests proving:

- dashboard success + monitor failure still renders metric cards;
- Activity hide/show does not call stats/monitor/ready again;
- clicking refresh calls all three reads again.

- [ ] **Step 2: Run the tests to verify they fail**

Run: `npm test -- --run tests/pages/dashboard-page.test.tsx`

Expected: Activity/refresh assertions fail against the current single `load` function.

- [ ] **Step 3: Replace the manual effect with three queries**

Use `useQuery` for stats, monitor, and readiness with keys from Task 1. Derive `lastLoadedAt` from `dashboard.dataUpdatedAt`. Manual refresh calls `refetch()` on all three. Remove read-side `useEffect`.

- [ ] **Step 4: Run the focused test**

Run: `npm test -- --run tests/pages/dashboard-page.test.tsx`

Expected: PASS.

- [ ] **Step 5: Commit**

```powershell
git add apps/forge-admin/web/src/pages/dashboard.tsx apps/forge-admin/web/tests/pages/dashboard-page.test.tsx
git commit -m "refactor(admin): query dashboard resources"
```

---

### Task 5: Profile Independent Queries

**Files:**

- Modify: `apps/forge-admin/web/src/pages/profile.tsx`
- Create: `apps/forge-admin/web/tests/pages/profile.test.tsx`

**Interfaces:**

- Consumes: `adminQueryKeys.profile.*`
- Consumes: `queryPolicy.reference`, `queryPolicy.page`

- [ ] **Step 1: Write failing profile tests**

Cover:

- departments fail but identity/security still render;
- Activity hide/show does not repeat profile reads;
- MFA/API-key queries remain disabled until security status says their surfaces are wired.

- [ ] **Step 2: Run the test to verify it fails**

Run: `npm test -- --run tests/pages/profile.test.tsx`

Expected: FAIL because profile reads are inside one `useEffect`.

- [ ] **Step 3: Replace the effect with independent queries**

Use queries for identity, departments, roles, security status, MFA state, and API keys. Use `enabled` for optional MFA/API-key surfaces. Explicit profile refresh refetches those queries.

- [ ] **Step 4: Run the focused test**

Run: `npm test -- --run tests/pages/profile.test.tsx`

Expected: PASS.

- [ ] **Step 5: Commit**

```powershell
git add apps/forge-admin/web/src/pages/profile.tsx apps/forge-admin/web/tests/pages/profile.test.tsx
git commit -m "refactor(admin): query profile resources"
```

---

### Task 6: MCP and KB Page Queries

**Files:**

- Modify: `apps/forge-admin/web/src/admin/modules/mcp/McpPage.tsx`
- Create: `apps/forge-admin/web/tests/pages/mcp-page.test.tsx`
- Modify: `apps/forge-admin/web/src/admin/modules/kb/KbPage.tsx`
- Create: `apps/forge-admin/web/tests/pages/kb-page.test.tsx`

**Interfaces:**

- Consumes: `adminQueryKeys.mcp.*`, `adminQueryKeys.kb.*`
- Consumes: `queryPolicy.reference`, `queryPolicy.page`

- [ ] **Step 1: Write failing MCP/KB tests**

MCP: Activity restore keeps tools/audit at one call each; refresh calls both again.

KB: status restores without a call; submitting the same search explicitly refetches; a different audience uses a different query key.

- [ ] **Step 2: Run the tests to verify they fail**

Run: `npm test -- --run tests/pages/mcp-page.test.tsx tests/pages/kb-page.test.tsx`

Expected: FAIL on duplicate Activity-restore reads.

- [ ] **Step 3: Migrate both pages**

Replace MCP `useEffect/load` with two queries. Replace KB status effect with a query and model submitted search input as query state with `enabled`; the search button triggers `refetch()` for the current input.

- [ ] **Step 4: Run focused tests**

Run: `npm test -- --run tests/pages/mcp-page.test.tsx tests/pages/kb-page.test.tsx`

Expected: PASS.

- [ ] **Step 5: Commit**

```powershell
git add apps/forge-admin/web/src/admin/modules/mcp/McpPage.tsx apps/forge-admin/web/src/admin/modules/kb/KbPage.tsx apps/forge-admin/web/tests/pages/mcp-page.test.tsx apps/forge-admin/web/tests/pages/kb-page.test.tsx
git commit -m "refactor(admin): query mcp and kb resources"
```

---

### Task 7: Messaging Campaigns and Permission Codes

**Files:**

- Modify: `apps/forge-admin/web/src/admin/modules/messaging/campaigns.tsx`
- Modify: `apps/forge-admin/web/tests/pages/messaging-campaigns.test.tsx`
- Create: `apps/forge-admin/web/src/pages/crud/use-permission-codes.ts`
- Modify: `apps/forge-admin/web/src/pages/crud-page.tsx`
- Test: `apps/forge-admin/web/tests/pages/crud-permission-codes.test.tsx`

**Interfaces:**

- Consumes: `adminQueryKeys.messaging.*`, `adminQueryKeys.permissions.codes()`
- Produces: `usePermissionCodes(): { codes: string[]; loading: boolean; reload(): Promise<void> }`

- [ ] **Step 1: Write failing tests**

Cover campaigns channels/suppressions not reloading on Activity restore. Add a permission-code test proving two consumers share one request and an explicit reload triggers a second request.

- [ ] **Step 2: Run tests to verify they fail**

Run: `npm test -- --run tests/pages/messaging-campaigns.test.tsx tests/pages/crud-permission-codes.test.tsx`

Expected: FAIL because both reads use component-local effects.

- [ ] **Step 3: Migrate reads and write invalidation**

Use queries for campaign channels and suppressions. After add/remove suppression, invalidate `adminQueryKeys.messaging.suppressions()`. Replace both CRUD permission-code effects with `usePermissionCodes`.

- [ ] **Step 4: Run focused tests**

Run: `npm test -- --run tests/pages/messaging-campaigns.test.tsx tests/pages/crud-permission-codes.test.tsx`

Expected: PASS.

- [ ] **Step 5: Commit**

```powershell
git add apps/forge-admin/web/src/admin/modules/messaging/campaigns.tsx apps/forge-admin/web/tests/pages/messaging-campaigns.test.tsx apps/forge-admin/web/src/pages/crud/use-permission-codes.ts apps/forge-admin/web/src/pages/crud-page.tsx apps/forge-admin/web/tests/pages/crud-permission-codes.test.tsx
git commit -m "refactor(admin): query campaign and permission reference data"
```

---

### Task 8: Guardrail, Documentation, and Final Verification

**Files:**

- Create: `apps/forge-admin/web/scripts/check-query-boundaries.mjs`
- Modify: `apps/forge-admin/web/package.json`
- Modify: `docs/FRONTENDS.md`
- Test: `apps/forge-admin/web/tests/admin/query-boundary-check.test.ts`

**Interfaces:**

- Produces: npm script `check:query-boundaries`
- Guardrail exits non-zero for a read call inside `useEffect` in pages/modules.
- Allowlist: `src/pages/login.tsx` and command-only files with an inline comment `query-boundary-exception:`.

- [ ] **Step 1: Write the failing guardrail test**

Use a temporary fixture directory with one compliant file and one violating file. Assert the checker passes the first and rejects the second.

- [ ] **Step 2: Run the test to verify it fails**

Run: `npm test -- --run tests/admin/query-boundary-check.test.ts`

Expected: FAIL because the checker does not exist.

- [ ] **Step 3: Implement the checker and update docs**

Detect `useEffect` blocks containing `adminApi.` or `client.get` under `src/pages` and `src/admin/modules`, honoring explicit exception comments. Add the npm script and document the standard in `docs/FRONTENDS.md`.

- [ ] **Step 4: Run focused checks**

Run: `npm test -- --run tests/admin/query-boundary-check.test.ts`

Run: `npm run check:query-boundaries`

Expected: both PASS.

- [ ] **Step 5: Run full verification**

Run: `npm test`

Run: `npm run typecheck`

Run: `npm run lint`

Run: `npm run build`

Run: `node scripts/check-admin-frontends.mjs`

Run: `git diff --check`

Expected: all commands exit 0; only existing bundle-size and jsdom warnings may remain.

- [ ] **Step 6: Commit**

```powershell
git add apps/forge-admin/web/scripts/check-query-boundaries.mjs apps/forge-admin/web/package.json apps/forge-admin/web/tests/admin/query-boundary-check.test.ts docs/FRONTENDS.md
git commit -m "docs(admin): enforce query boundaries"
```
