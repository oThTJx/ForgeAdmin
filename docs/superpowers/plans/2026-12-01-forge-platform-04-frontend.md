# Forge Platform 04: Frontend SDK and Shells Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Replace five copied frontend runtimes with one generated Admin specification, shared headless core, React/Vue adapters, and thin visual shells.

**Architecture:** Add workspace packages for Admin types, API/auth/menu/resource runtime, React bindings, and Vue bindings. Migrate each shell to consume shared source packages while preserving independent build artifacts and visual identity.

**Tech Stack:** TypeScript, pnpm workspaces, JSON Schema, Refine, TanStack Query, React 18, Vue 3, Vite, Vitest, Playwright.

**Spec:** [Forge Platform Foundation Design](../specs/2026-12-01-forge-platform-foundation-design.md)

## Global Constraints

- `packages/admin-spec/admin-schema.json` is the only frontend resource authority.
- Every generated artifact includes the schema checksum.
- API clients use cookie credentials and stable error envelopes.
- Menu component keys are validated against every enabled shell.
- Shells may share source packages but must build independently.
- Forge Admin must build after every task.

## Review Focus

- A schema field is hidden for list but remains editable or filterable in a shell.
- A shell registry omits a server component key and the page silently disappears.
- Refine's official REST provider sends nested filters that the core client mishandles.
- A custom endpoint bypasses the common 401/idempotency/error handling path.
- Shared package changes force all shells to use one visual toolkit.

---

### Task 1: Add Shared Frontend Workspace Packages

**Files:**
- Modify: `pnpm-workspace.yaml`
- Modify: `package.json`
- Create: `packages/admin-spec/package.json`
- Create: `packages/admin-spec/tsconfig.json`
- Create: `packages/admin-spec/src/index.ts`
- Create: `packages/admin-spec/src/generated.ts`
- Create: `packages/admin-spec/src/validate.ts`
- Create: `packages/admin-spec/scripts/generate.mjs`
- Create: `packages/admin-spec/tests/schema.test.ts`
- Modify: `packages/admin-spec/admin-schema.json`

**Interfaces:**
- Consumes: Rust-exported `admin-schema.json`.
- Produces:
  - Package `@forge/admin-spec`.
  - `AdminSchemaDocument`, `AdminResourceSpec`, `AdminFieldSpec`, `AdminActionSpec`.
  - Literal generated `RESOURCES`, `RESOURCE_IDS`, and `ResourceTypeMap` entries
    for every schema resource and field.
  - `ResourceId` as the literal union of generated resource IDs.
  - `decodeAdminSchema(value: unknown): AdminSchemaDocument`.
  - `ADMIN_SCHEMA_CHECKSUM`.

- [ ] **Step 1: Write failing generator tests**

Test that:

- generated types compile.
- checksum matches the source JSON.
- generated resource constants expose typed IDs, field keys, actions, and
  component keys instead of only a generic document type.
- duplicate resource IDs fail validation.
- unknown schema major version fails.

- [ ] **Step 2: Run and verify failure**

Run: `pnpm --filter @forge/admin-spec test`

Expected: FAIL because the package does not exist.

- [ ] **Step 3: Add workspace and package scaffolding**

Include `packages/*` in `pnpm-workspace.yaml`. Add scripts for `generate`, `lint`,
`typecheck`, `test`, and `build`.

Use a deterministic generator based on `json-schema-to-typescript` or a
purpose-built emitter that preserves stable property names and unions.

- [ ] **Step 4: Generate types and validator**

The generator reads `admin-schema.json` and emits `src/generated.ts` with:

- runtime schema document validation.
- literal resource IDs and field keys.
- per-resource row/input types derived from field schemas.
- action and component-key unions.
- the source SHA-256.

- [ ] **Step 5: Run tests**

Run:

```bash
pnpm --filter @forge/admin-spec generate
pnpm --filter @forge/admin-spec typecheck
pnpm --filter @forge/admin-spec test
```

Expected: PASS.

- [ ] **Step 6: Commit**

```bash
git add pnpm-workspace.yaml package.json packages/admin-spec
git commit -m "feat: add generated admin specification package"
```

### Task 2: Build The Headless Admin Core

**Files:**
- Create: `packages/admin-core/package.json`
- Create: `packages/admin-core/tsconfig.json`
- Create: `packages/admin-core/src/index.ts`
- Create: `packages/admin-core/src/http/client.ts`
- Create: `packages/admin-core/src/http/errors.ts`
- Create: `packages/admin-core/src/http/idempotency.ts`
- Create: `packages/admin-core/src/query/filters.ts`
- Create: `packages/admin-core/src/auth/provider.ts`
- Create: `packages/admin-core/src/access/access.ts`
- Create: `packages/admin-core/src/menu/tree.ts`
- Create: `packages/admin-core/src/resources/runtime.ts`
- Create: `packages/admin-core/src/resources/saved-views.ts`
- Create: `packages/admin-core/src/i18n/bundles.ts`
- Create: `packages/admin-core/src/capabilities.ts`
- Create: `packages/admin-core/tests/http.test.ts`
- Create: `packages/admin-core/tests/query.test.ts`
- Create: `packages/admin-core/tests/resources.test.ts`
- Create: `packages/admin-core/tests/saved-views.test.ts`

**Interfaces:**
- Consumes: `@forge/admin-spec`.
- Produces:
  - `AdminApiClient`
  - `CreateAdminClientOptions`
  - `AuthProvider`
  - `AccessProvider`
  - `AdminResourceRuntime`
  - `SavedViewProvider`
  - `I18nBundle`
  - `buildListQuery(request) -> URLSearchParams`.

- [ ] **Step 1: Write core tests**

Test:

- `credentials: "include"`.
- 401 invokes `onUnauthorized` once.
- error envelope maps to `AdminApiError`.
- write requests add a supplied idempotency key.
- nested filters produce exact query keys.
- relation metadata remains absent for inaccessible targets.
- role/permission changes invalidate local caches.
- saved views reject fields the current principal cannot use.

- [ ] **Step 2: Run and verify failure**

Run: `pnpm --filter @forge/admin-core test`

Expected: FAIL.

- [ ] **Step 3: Implement the API client**

Centralize:

- Fetch.

- Cookies.

- Request/response JSON.

- Stable error mapping.

- Trace/request IDs.

- Idempotency keys.

- Retry-safe GET cancellation.

- Unauthorized handling.

Do not depend on React or Vue.

- [ ] **Step 4: Implement query encoding**

Normalize Refine filters, sorters, pagination, relation expansion, and custom
meta into the backend contract. Reject unsupported operators client-side.

- [ ] **Step 5: Implement auth/access/menu/resource state**

Expose framework-neutral stores or service objects. UI adapters may wrap them in
React context or Vue composables. Save views through the backend provider; do
not store full query definitions only in browser localStorage.

- [ ] **Step 6: Run tests**

Run:

```bash
pnpm --filter @forge/admin-core typecheck
pnpm --filter @forge/admin-core test
```

Expected: PASS.

- [ ] **Step 7: Commit**

```bash
git add packages/admin-core
git commit -m "feat: add headless admin runtime"
```

### Task 3: Add React Admin Adapter

**Files:**
- Create: `packages/admin-react/package.json`
- Create: `packages/admin-react/tsconfig.json`
- Create: `packages/admin-react/src/index.ts`
- Create: `packages/admin-react/src/refine/data-provider.ts`
- Create: `packages/admin-react/src/refine/auth-provider.ts`
- Create: `packages/admin-react/src/refine/access-provider.ts`
- Create: `packages/admin-react/src/context.tsx`
- Create: `packages/admin-react/src/resource-hooks.ts`
- Create: `packages/admin-react/tests/providers.test.tsx`

**Interfaces:**
- Consumes: `@forge/admin-core`, `@forge/admin-spec`.
- Produces:
  - `createRefineDataProvider(client)`
  - `createRefineAuthProvider(auth)`
  - `createRefineAccessProvider(access)`
  - `AdminProvider`
  - `useAdminResource(resourceId)`
  - `useAdminAction(resourceId, actionName)`.

- [ ] **Step 1: Write provider conformance tests**

Run CRUD, nested filters, pagination, custom action, 401, and access-control
cases against the React adapter.

- [ ] **Step 2: Run and verify failure**

Run: `pnpm --filter @forge/admin-react test`

Expected: FAIL.

- [ ] **Step 3: Implement Refine providers**

As the base-admin project already targets a Refine-style API, use one translation
layer for Refine conventions. Do not copy the root `forge-provider.ts` into each
shell.

- [ ] **Step 4: Implement React context and hooks**

Keep visual components out of this package. It may depend on React and Refine,
but not Ant Design, shadcn, Tailwind, or a router.

- [ ] **Step 5: Run tests**

Run:

```bash
pnpm --filter @forge/admin-react typecheck
pnpm --filter @forge/admin-react test
```

Expected: PASS.

- [ ] **Step 6: Commit**

```bash
git add packages/admin-react
git commit -m "feat: add shared react admin adapter"
```

### Task 4: Add Vue Admin Adapter

**Files:**
- Create: `packages/admin-vue/package.json`
- Create: `packages/admin-vue/tsconfig.json`
- Create: `packages/admin-vue/src/index.ts`
- Create: `packages/admin-vue/src/provider.ts`
- Create: `packages/admin-vue/src/use-admin.ts`
- Create: `packages/admin-vue/src/use-resource.ts`
- Create: `packages/admin-vue/src/use-auth.ts`
- Create: `packages/admin-vue/tests/provider.test.ts`

**Interfaces:**
- Consumes: `@forge/admin-core`.
- Produces:
  - `installAdminVue(client)`
  - `useAdmin()`
  - `useAdminResource(resourceId)`
  - `useAdminAuth()`.

- [ ] **Step 1: Write Vue adapter tests**

Test auth, permissions, nested filters, list pagination, custom actions, and
available resources.

- [ ] **Step 2: Run and verify failure**

Run: `pnpm --filter @forge/admin-vue test`

Expected: FAIL.

- [ ] **Step 3: Implement Vue-native state**

Use Vue reactivity/composables or Vue Query, but rely on `admin-core` for
networking and domain behavior.

- [ ] **Step 4: Run tests**

Run:

```bash
pnpm --filter @forge/admin-vue typecheck
pnpm --filter @forge/admin-vue test
```

Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add packages/admin-vue
git commit -m "feat: add shared vue admin adapter"
```

### Task 5: Add Admin Contract Conformance Suite

**Files:**
- Create: `packages/admin-spec/tests/conformance.ts`
- Create: `packages/admin-core/tests/conformance.test.ts`
- Create: `packages/admin-react/tests/conformance.test.tsx`
- Create: `packages/admin-vue/tests/conformance.test.ts`
- Modify: `package.json`

**Interfaces:**
- Consumes: all frontend packages.
- Produces: `runAdminProviderConformance(factory)` fixture used by every adapter.

- [ ] **Step 1: Define conformance cases**

Cover:

- list/get/create/update/delete/deleteMany.

- offset pagination.

- nested filters.

- sorters.

- custom action.

- permission denial.

- 401 handling.

- idempotency replay.

- optimistic-lock conflict.

- relation expansion.

- schema projection.

- saved-view create/update/delete and current-access revalidation.

- [ ] **Step 2: Run and verify adapters fail where behavior is missing**

Run: `pnpm test:admin-conformance`

Expected: FAIL.

- [ ] **Step 3: Add missing shared behavior**

Fix `admin-core`, not individual shells, whenever the failure belongs to shared
domain behavior.

- [ ] **Step 4: Run conformance**

Run: `pnpm test:admin-conformance`

Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add packages package.json
git commit -m "test: add admin provider conformance suite"
```

### Task 6: Migrate React Shells

**Files:**
- Modify: `apps/forge-admin/web/package.json`
- Modify: `apps/forge-admin/web-shadcn/package.json`
- Modify: `apps/forge-admin/web-tailadmin/package.json`
- Modify: `apps/forge-admin/web/src`
- Modify: `apps/forge-admin/web-shadcn/src`
- Modify: `apps/forge-admin/web-tailadmin/src`
- Create: `apps/forge-admin/web/src/shell/manifest.ts`
- Create: `apps/forge-admin/web-shadcn/src/shell/manifest.ts`
- Create: `apps/forge-admin/web-tailadmin/src/shell/manifest.ts`

**Interfaces:**
- Consumes: `@forge/admin-spec`, `@forge/admin-core`, `@forge/admin-react`.
- Produces: thin React shells with local theme/layout/component registry only.

- [ ] **Step 1: Write shell manifest tests**

Each manifest exports:

```ts
export type ShellManifest = {
  name: string;
  schemaChecksum: string;
  componentKeys: ReadonlySet<string>;
};
```

- [ ] **Step 2: Run and verify failure**

Run: `pnpm --filter forge-admin-web build`

Expected: FAIL until shell manifests and shared dependencies exist.

- [ ] **Step 3: Remove duplicated domain code**

Delete local copies of:

- API clients.

- Auth state.

- Menu trees.

- permissions.

- resource definitions.

- list view persistence.

- Excel parsing.

- i18n business dictionaries.

Keep only visual components, layout, theme, and component registry.

- [ ] **Step 4: Wire local compatibility exports**

Provide thin local files that re-export shared package APIs where an existing
page imports a stable local path. Remove those shims before the final task.

- [ ] **Step 5: Run all React shell checks**

Run:

```bash
pnpm --filter forge-admin-web lint typecheck build
pnpm --filter forge-admin-web-shadcn lint typecheck build
pnpm --filter forge-admin-web-tailadmin lint typecheck build
```

Expected: PASS.

- [ ] **Step 6: Commit**

```bash
git add apps/forge-admin/web apps/forge-admin/web-shadcn apps/forge-admin/web-tailadmin
git commit -m "refactor: move react shells onto shared admin sdk"
```

### Task 7: Migrate Vue Shells

**Files:**
- Modify: `apps/forge-admin/web-vben/package.json`
- Modify: `apps/forge-admin/web-soybean/package.json`
- Modify: `apps/forge-admin/web-vben/src`
- Modify: `apps/forge-admin/web-soybean/src`
- Create: `apps/forge-admin/web-vben/src/shell/manifest.ts`
- Create: `apps/forge-admin/web-soybean/src/shell/manifest.ts`

**Interfaces:**
- Consumes: `@forge/admin-spec`, `@forge/admin-core`, `@forge/admin-vue`.
- Produces: thin Vue shells with local theme/layout/component registry only.

- [ ] **Step 1: Wire shared packages**

Replace the duplicated `src/admin-vue` and duplicate `src/admin-core` logic with
shared package imports.

- [ ] **Step 2: Preserve visual behavior**

Keep shell-specific layout, menu rendering, theme tokens, custom page components,
and component-key registry.

- [ ] **Step 3: Run Vue checks**

Run:

```bash
pnpm --filter forge-admin-web-vben lint typecheck build
pnpm --filter forge-admin-web-soybean lint typecheck build
```

Expected: PASS.

- [ ] **Step 4: Commit**

```bash
git add apps/forge-admin/web-vben apps/forge-admin/web-soybean
git commit -m "refactor: move vue shells onto shared admin sdk"
```

### Task 8: Add Component Registry And Schema Consistency Gate

**Files:**
- Create: `scripts/check-admin-frontends.mjs`
- Modify: `package.json`
- Modify: `scripts/check-frontend-isolation.sh`
- Modify: `.github/workflows/ci.yml`

**Interfaces:**
- Consumes: schema artifact and shell manifests.
- Produces: CI failure when a resource/component is missing or schemas drift.

- [ ] **Step 1: Write the failing consistency script test**

Create fixture schemas and manifests where one component key is missing. Assert
the script exits non-zero.

- [ ] **Step 2: Implement checks**

Check:

- schema checksum passed through packages and manifests.

- all resource routes map to component key or custom shell page.

- all menu keys registered in each shell.

- English and Chinese dictionary keys match.

- no cross-app imports.

- no duplicated `src/admin-core` or `src/admin-vue` domain implementations.

- [ ] **Step 3: Run checks**

Run:

```bash
node scripts/check-admin-frontends.mjs
pnpm typecheck
pnpm build
```

Expected: PASS.

- [ ] **Step 4: Commit**

```bash
git add scripts package.json .github/workflows/ci.yml
git commit -m "ci: enforce admin schema and shell consistency"
```

### Task 9: Remove Frontend Compatibility Shims

**Files:**
- Delete: `apps/forge-admin/web/src/admin-core/`
- Delete: `apps/forge-admin/web-shadcn/src/admin-core/`
- Delete: `apps/forge-admin/web-tailadmin/src/admin-core/`
- Delete: `apps/forge-admin/web-vben/src/admin-core/`
- Delete: `apps/forge-admin/web-vben/src/admin-vue/`
- Delete: `apps/forge-admin/web-soybean/src/admin-core/`
- Delete: `apps/forge-admin/web-soybean/src/admin-vue/`
- Modify: `docs/FRONTENDS.md`
- Modify: `docs/STANDARDS.md`
- Modify: `CHANGELOG.md`

**Interfaces:**
- Consumes: Tasks 1-8.
- Produces: no remaining duplicate Admin runtime source.

- [ ] **Step 1: Search for obsolete imports**

Run: `rg "admin-core|admin-vue|forge-provider|resources\\.ts" apps/forge-admin/web*`

Expected: only shell-local adapters and component imports remain.

- [ ] **Step 2: Delete compatibility shims**

Remove files only after all imports point to shared packages.

- [ ] **Step 3: Rewrite frontend architecture documentation**

Document shared source packages, independent shell builds, visual ownership, and
schema checksum behavior.

- [ ] **Step 4: Run complete frontend verification**

Run:

```bash
pnpm lint
pnpm typecheck
pnpm build
node scripts/check-admin-frontends.mjs
bash scripts/check-frontend-isolation.sh
```

Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add apps/forge-admin docs/FRONTENDS.md docs/STANDARDS.md CHANGELOG.md
git commit -m "refactor: remove duplicated frontend admin runtime"
```




