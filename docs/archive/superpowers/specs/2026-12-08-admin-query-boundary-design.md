> **Historical.** Completed plan/spec. Paths and commands may be stale; current code and live docs win. Authority: `docs/STANDARDS.md`.

# Spec: Admin query boundary and page data-fetching standard

**Status:** Proposed  
**Date:** 2026-12-08  
**Owner:** Product UI (`apps/forge-admin/web`)  
**Mode:** Operate  
**Scope:** Admin frontend server-state reads, page caching, ProTable requests,
mutation invalidation, and data-fetch guardrails

## 1. Objective

Standardize every Admin page on one server-state contract:

- TanStack Query owns page-resource caching and invalidation.
- A page tab switch must not create an implicit request.
- A genuine remount with the same query identity must reuse cached data.
- Explicit refresh, pagination, filtering, sorting, and mutation invalidation
  must still request fresh data.
- Page components must not implement ad-hoc response caches or data reads in
  `useEffect`.

The standard applies to resources read for display and page state. Command-like
operations and external protocol flows remain direct calls where Query is not
the correct authority.

## 2. Current evidence

The following patterns currently coexist:

- Simple page resources use `useAsyncResource`.
- CRUD list data uses `useCrudList`.
- Identity uses `useIdentity`.
- Saved views use `useQuery` after the 2026-12-08 migration.
- Dashboard, profile, MCP, KB, messaging campaigns, and CRUD helper components
  still perform reads in `useEffect`.
- Members and login logs use ProTable `request` callbacks with page-specific
  loading/error/caching behavior.
- Members currently has a page-local Query cache helper. It proves the need for
  a shared ProTable adapter but must not remain a one-off pattern.

Representative code:

- [`dashboard.tsx`](../../../apps/forge-admin/web/src/pages/dashboard.tsx)
- [`profile.tsx`](../../../apps/forge-admin/web/src/pages/profile.tsx)
- [`McpPage.tsx`](../../../apps/forge-admin/web/src/admin/modules/mcp/McpPage.tsx)
- [`KbPage.tsx`](../../../apps/forge-admin/web/src/admin/modules/kb/KbPage.tsx)
- [`campaigns.tsx`](../../../apps/forge-admin/web/src/admin/modules/messaging/campaigns.tsx)
- [`crud-page.tsx`](../../../apps/forge-admin/web/src/pages/crud-page.tsx)
- [`login-logs.tsx`](../../../apps/forge-admin/web/src/pages/login-logs.tsx)
- [`members.tsx`](../../../apps/forge-admin/web/src/pages/members.tsx)

## 3. Goals

1. Introduce shared query keys, policies, and ProTable cache primitives.
2. Remove page data fetching from `useEffect`.
3. Make loading, error, stale data, and refresh state derive from Query.
4. Preserve page behavior and presentation while standardizing data flow.
5. Add regression tests for Activity resume, genuine remount, explicit reload,
   pagination/filter identity, and mutation invalidation.
6. Add a guardrail that prevents new page-level ad-hoc reads.

## 4. Non-goals

- Replacing React Router, Refine, ProTable, or Ant Design.
- Reworking visual page design.
- Combining unrelated endpoints into one generic backend API.
- Converting command APIs, chat, captcha, login, or signed uploads into Query.
- Introducing a second cache, generic repository abstraction, or global state
  store.
- Changing backend schemas or contribution contracts.

## 5. Standard contract

### 5.1 Server reads

All non-command server reads used by a page go through TanStack Query.

- Use `useAsyncResource` for a single simple resource that needs the existing
  Admin loading contract.
- Use `useQuery`/`useQueries` for composite pages or independently refreshable
  resources.
- Use the shared ProTable adapter for paginated ProTable resources.
- A page component must not call `client.get` or an API read method from
  `useEffect`.

### 5.2 Query keys

Query keys are defined in a typed factory under `src/admin/query/`.

Each key includes every input that changes the response:

- resource identity;
- page and page size;
- committed search/filter/sort values;
- explicit scope or mode inputs;
- identity scope where response ownership depends on the user.

Keys must be stable by value. Ad-hoc page arrays are not permitted once the
factory contains that resource.

### 5.3 Query policies

Shared policies define freshness and retention by data class:

- Reference data: roles, departments, permission codes, channels, saved views.
- Page data: normal administrative lists and summaries.
- Live data: runtime monitoring and other intentionally polled resources.

Initial policy targets:

| Class | Freshness | Retain while app remains open | Remount refetch |
|---|---:|---|---|
| Reference | 5 minutes | Yes | No |
| Page | 30 seconds | Yes | No |
| Live | Refresh only while visible | Yes | No implicit tab-switch fetch |

Exact constants live in one module and may be adjusted without changing page
code.

### 5.4 ProTable adapter

A shared adapter owns:

- query-key construction for page + search/sort/filter inputs;
- cached page loading;
- explicit cache-bypass reload;
- prefix invalidation for a resource;
- the return shape required by ProTable.

The ProTable refresh action must call cache invalidation before reloading.
Returning cached data from an explicit refresh is invalid behavior.

### 5.5 Mutations

Server writes use `useMutation` when the page needs any of:

- optimistic updates or rollback;
- precise cache updates;
- invalidation across multiple resources;
- shared pending/error behavior;
- post-write navigation or confirmation timing.

Successful writes update or invalidate the exact affected keys. Unrelated page
caches remain untouched.

### 5.6 Loading and errors

Query state is the source of truth:

- first load with no data: page-shaped skeleton or table loading;
- refresh with existing data: keep data visible;
- error with existing data: preserve data and surface refresh failure;
- error without data: page-level error state with retry;
- hidden pages: no visible loading changes and no polling.

Command-local `busy` state is allowed only for the command itself.

### 5.7 Visibility and polling

Polling is visible-only:

- use `usePageVisible`;
- stop timers/intervals while a tab is hidden;
- do not trigger an immediate request merely because the page was hidden and
  restored, unless the resource policy explicitly requires visible revalidation.
- runtime monitoring may revalidate on return because it is a live resource.

## 6. Architecture

### 6.1 New query foundation

```text
apps/forge-admin/web/src/admin/query/
  keys.ts       # typed key factories
  policies.ts   # shared freshness/retention constants
  pro-table.ts  # cache-backed ProTable loader and invalidation helpers
```

The existing `src/shell/use-async-resource.ts` remains the adapter for simple
page resources. The existing global QueryClient defaults remain the baseline
tab-lifecycle policy.

### 6.2 Page data flow

```text
page input
  -> typed query key
  -> useQuery / useAsyncResource / ProTable adapter
  -> TanStack Query cache
  -> page loading/data/error projection
  -> user command or explicit refresh
  -> mutation update / exact invalidation
```

No page-local response map, request sequence counter, or cancellation-only
cache is introduced.

### 6.3 Composite pages

Dashboard and profile use separate queries per independently useful resource.
They compose query states at presentation time rather than flattening all data
into one manual `loading` state.

Examples:

- Dashboard: stats, monitor snapshot, readiness.
- Profile: identity, departments, roles, security status, MFA state, API keys.

This preserves partial success and allows each resource to use the appropriate
freshness policy.

## 7. Exceptions

Direct `client`/`fetch` calls remain valid for:

- login and captcha;
- signed object-storage uploads and downloads;
- AI chat and streaming-style commands;
- provider/model test commands;
- browser APIs and external URLs;
- mutation bodies executed in response to an explicit user command.

These are command or protocol boundaries, not page-resource caches.

## 8. Migration plan

### Phase 1: Foundation

- Add query key factories for migrated resources.
- Add shared policies.
- Add the ProTable adapter.
- Add shared test helpers for Activity and QueryClient.

### Phase 2: ProTable pages

- Move members from the page-local cache helper to the shared adapter.
- Move login logs to the shared adapter.
- Verify search, pagination, explicit refresh, and mutation refresh.

### Phase 3: Manual-effect pages

Migrate:

- dashboard;
- profile;
- MCP;
- KB status and search-as-query result;
- messaging campaign channels and suppressions;
- CRUD permission-code reads.

### Phase 4: Standards

- Update `docs/FRONTENDS.md`.
- Add a static boundary check for page data reads in `useEffect`.
- Remove superseded page-local helpers.

## 9. Testing

Each shared primitive requires behavior tests:

- hidden Activity -> visible does not request;
- genuine remount with the same key reuses cache;
- explicit reload invalidates and requests;
- changed pagination/filter creates a distinct key;
- mutation invalidation refreshes affected data only;
- hidden live resource stops polling.

Page migrations require focused tests where behavior is not already covered:

- members and login logs ProTable cache/reload;
- dashboard partial success;
- profile independent resource states;
- MCP and KB Activity resume;
- messaging campaigns channels/suppressions resume;
- duplicate permission-code read is removed through a shared hook.

## 10. Acceptance criteria

| # | Scenario | Expected |
|---|---|---|
| A1 | Switch away and back to an open page | No implicit page read |
| A2 | Genuine remount with same inputs | Cached data, no duplicate read |
| A3 | Explicit refresh | Network read occurs |
| A4 | Pagination/filter change | New key and new read |
| A5 | Mutation succeeds | Exact affected keys refresh |
| A6 | Hidden live page | Polling stops |
| A7 | Logout/identity change | Query cache clears |
| A8 | Partial composite failure | Successful regions remain visible |
| A9 | New page-level data `useEffect` | Guardrail fails |

## 11. Risks and controls

| Risk | Control |
|---|---|
| Broad migration causes regressions | Phase by shared pattern; focused tests before each phase |
| Query keys omit filters | Typed key factories and page tests |
| Explicit refresh accidentally hits cache | Adapter invalidates before reload |
| Composite pages hide partial failure | Independent queries and presentation tests |
| Mutation invalidates too broadly | Exact key updates or scoped invalidation |
| Standards drift again | Static guardrail and documented exceptions |

## 12. Documentation impact

- Update `docs/FRONTENDS.md` with the final read, key, mutation, and exception
  rules.
- Reference `docs/ADR/025-rust-native-runtime-boundaries.md` as the authority for
  TanStack Query ownership.
