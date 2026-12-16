> **Historical.** Completed plan/spec. Paths and commands may be stale; current code and live docs win. Authority: `docs/STANDARDS.md`.

# Forge Admin Mobile Adapt Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Make Forge Admin phone-usable at mature-product quality (shell → list → forms) with feature parity, via shared compact primitives—not CSS-only patches.

**Architecture:** Introduce `src/layout/compact/` primitives (`useCompactLayout`, `ActionOverflow`, `FilterSurface`, `ResourceListBody`, `OverlayShell`), wire them into `AdminLayout` / `MultiTabs` / `HeaderActions` and shared `crud-page`, then tighten specialty pages. Desktop (`!compact`) keeps current ProTable / dialog widths.

**Tech Stack:** React 18, Ant Design 5, ProComponents, `@dnd-kit`, Vitest + Testing Library, existing Vite aliases `@/` / relative `src/`.

**Spec:** `docs/superpowers/specs/2026-12-07-admin-mobile-adapt-design.md` (v2)

## Review amendments (2026-12-07)

Critical review before Inline execution — apply these overrides wherever they conflict with earlier task text:

1. **No `@testing-library/user-event`** in this package. All interaction tests use `@testing-library/react` `fireEvent` only.
2. **Do not depend on ProTable `tableRender`.** Prefer ProTable 3 `tableViewRender` if typings expose it; otherwise use the **controlled dual-path**: `request` writes `listRows`/`listTotal` into state; when `compact`, render toolbar + `FilterSurface` + `ResourceListBody` + `Pagination` and keep a hidden/mounted ProTable only if needed for `actionRef` — simplest working shape is compact branch that does **not** mount ProTable table DOM and instead calls the same async loader used by `request`.
3. **Filter state**: one `Form` instance (or `searchFormRef`) shared by desktop ProTable search and compact `FilterSurface` children; Apply copies values then `reload()`.
4. **Language switcher**: on compact, move into the user `Dropdown` (parity); do not leave it crowding the icon row if it overflows.
5. **Keyboard**: `OverlayShell` compact form footer uses safe-area; add `visualViewport` resize listener to set `--fa-vv-offset` on the footer when available (best-effort).
6. **Tree resources**: compact uses card list without nested expand chrome first; if unusable, fallback to container-horizontal-scroll table for that resource only.
7. **Branch**: implement on `feat/admin-mobile-adapt` (not `master`). Commits remain optional until the user asks.
8. **`100dvh`**: shell/content min-height uses `100dvh` with `100vh` fallback in `compact.css`.

## Global Constraints

- Vocabulary stays Module / Bundle / Profile / Seam / Contribution; no Extension worldview.
- Only touch `apps/forge-admin/web` product UI; no framework → apps edges; no second `web-*` or root `packages/`.
- Feature parity: do not drop import/export/batch/recycle/saved views/permissions; disclose via Overflow / FilterSurface.
- Compact breakpoint: `max-width: 768px` (`screens.md === false` / `useCompactLayout().compact`).
- Fullscreen control remains desktop-only on compact; lock / settings / assistant stay reachable.
- Prefer structured card list on compact over CSS `display:block` tables as the primary path.
- After structural frontend changes: `pnpm -C apps/forge-admin/web lint`, `pnpm -C apps/forge-admin/web typecheck`, `pnpm -C apps/forge-admin/web test`, and `node scripts/check-admin-frontends.mjs` from repo root when practical.
- Do not commit unless the user explicitly asks in-session; plan commit steps are optional checkpoints.

## File map

| Path | Role |
|------|------|
| `src/layout/compact/useCompactLayout.ts` | Shared breakpoint hook |
| `src/layout/compact/ActionOverflow.tsx` | Priority action rendering |
| `src/layout/compact/FilterSurface.tsx` | Compact filter trigger + drawer |
| `src/layout/compact/ResourceListBody.tsx` | Compact card list + selection bar |
| `src/layout/compact/OverlayShell.tsx` | Compact-aware Modal/Drawer wrapper |
| `src/layout/compact/index.ts` | Barrel exports |
| `src/layout/compact/compact.css` | Safe-area, sticky footer, card list, filter drawer |
| `src/styles.css` | Import `compact.css` |
| `src/layout/AdminLayout.tsx` | ProLayout mobile close-on-nav, compact content |
| `src/layout/HeaderActions.tsx` | Compact header + user-menu parity |
| `src/layout/MultiTabs.tsx` | Compact sensors / close visibility / scroll |
| `src/layout/SettingsDrawer.tsx` | Compact full-width via OverlayShell or class |
| `src/pages/crud-page.tsx` | Wire primitives; allow extract helpers in same folder if file stays unwieldy |
| `src/styles/responsive.css` / `dialogs.css` / `shell.css` | Align with primitives; demote block-table to fallback |
| `src/admin/shell/i18n/{en-US,zh-CN}.ts` | `common.filters`, `common.filterActive`, etc. |
| `tests/layout/compact-*.test.tsx` | Primitive unit tests |
| `tests/a11y/controls.test.tsx` | Update for compact header behavior |

---

### Task 1: `useCompactLayout` hook

**Files:**
- Create: `apps/forge-admin/web/src/layout/compact/useCompactLayout.ts`
- Create: `apps/forge-admin/web/src/layout/compact/index.ts`
- Test: `apps/forge-admin/web/tests/layout/compact-layout.test.tsx`

**Interfaces:**
- Produces: `useCompactLayout(): { compact: boolean }` where `compact === true` when viewport width `≤ 768`.

- [ ] **Step 1: Write the failing test**

```tsx
import { act, renderHook } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { useCompactLayout } from "../../src/layout/compact/useCompactLayout";

type Listener = (event: MediaQueryListEvent) => void;

function stubMatchMedia(initialMatches: boolean) {
  let matches = initialMatches;
  const listeners = new Set<Listener>();
  const mql = {
    get matches() {
      return matches;
    },
    media: "(max-width: 768px)",
    onchange: null,
    addEventListener: (_: string, listener: Listener) => listeners.add(listener),
    removeEventListener: (_: string, listener: Listener) => listeners.delete(listener),
    addListener: (listener: Listener) => listeners.add(listener),
    removeListener: (listener: Listener) => listeners.delete(listener),
    dispatchEvent: () => false,
  };
  Object.defineProperty(window, "matchMedia", {
    writable: true,
    configurable: true,
    value: (query: string) => {
      expect(query).toContain("768");
      return mql;
    },
  });
  return {
    setMatches(next: boolean) {
      matches = next;
      const event = { matches: next } as MediaQueryListEvent;
      listeners.forEach((listener) => listener(event));
    },
  };
}

describe("useCompactLayout", () => {
  afterEach(() => {
    vi.restoreAllMocks();
  });

  it("is compact at mobile width and updates on change", () => {
    const media = stubMatchMedia(true);
    const hook = renderHook(() => useCompactLayout());
    expect(hook.result.current.compact).toBe(true);

    act(() => media.setMatches(false));
    expect(hook.result.current.compact).toBe(false);
  });
});
```

- [ ] **Step 2: Run test to verify it fails**

Run: `pnpm -C apps/forge-admin/web exec vitest run tests/layout/compact-layout.test.tsx`
Expected: FAIL (module not found / hook missing)

- [ ] **Step 3: Implement hook + barrel**

```ts
// useCompactLayout.ts
import { useEffect, useState } from "react";

const QUERY = "(max-width: 768px)";

export function useCompactLayout(): { compact: boolean } {
  const [compact, setCompact] = useState(() =>
    typeof window !== "undefined" ? window.matchMedia(QUERY).matches : false,
  );

  useEffect(() => {
    const mql = window.matchMedia(QUERY);
    const onChange = (event: MediaQueryListEvent) => setCompact(event.matches);
    setCompact(mql.matches);
    mql.addEventListener("change", onChange);
    return () => mql.removeEventListener("change", onChange);
  }, []);

  return { compact };
}
```

```ts
// index.ts
export { useCompactLayout } from "./useCompactLayout";
```

- [ ] **Step 4: Run test to verify it passes**

Run: `pnpm -C apps/forge-admin/web exec vitest run tests/layout/compact-layout.test.tsx`
Expected: PASS

- [ ] **Step 5: Commit (only if user asked)**

```bash
git add apps/forge-admin/web/src/layout/compact apps/forge-admin/web/tests/layout/compact-layout.test.tsx
git commit -m "$(cat <<'EOF'
feat(admin-web): add useCompactLayout breakpoint hook

EOF
)"
```

---

### Task 2: `ActionOverflow` + i18n keys

**Files:**
- Create: `apps/forge-admin/web/src/layout/compact/ActionOverflow.tsx`
- Modify: `apps/forge-admin/web/src/layout/compact/index.ts`
- Modify: `apps/forge-admin/web/src/admin/shell/i18n/en-US.ts` (`common` block)
- Modify: `apps/forge-admin/web/src/admin/shell/i18n/zh-CN.ts` (`common` block)
- Test: `apps/forge-admin/web/tests/layout/action-overflow.test.tsx`

**Interfaces:**
- Consumes: `useCompactLayout` (or `compact: boolean` prop for testability)
- Produces:

```ts
export type ActionPriority = "primary" | "secondary" | "tertiary";

export type OverflowAction = {
  key: string;
  priority: ActionPriority;
  label: React.ReactNode;
  icon?: React.ReactNode;
  danger?: boolean;
  disabled?: boolean;
  onClick?: () => void;
  /** When set, render this node instead of a Button (e.g. Upload wrapper). */
  node?: React.ReactNode;
};

export function ActionOverflow(props: {
  compact: boolean;
  actions: OverflowAction[];
  moreLabel?: string;
}): JSX.Element;
```

Semantics: always render `primary` inline; when `compact`, fold `secondary`+`tertiary` into a `Dropdown` labeled `common.more`; when `!compact`, render `primary`+`secondary` inline and only fold `tertiary`.

- [ ] **Step 1: Add i18n keys** (reuse `common.more`; add filter keys used later)

In both locale files under `common`, ensure:

```ts
more: "More", // already exists (en) / 更多 (zh)
filters: "Filters", // en / 筛选 zh — add if missing on common
filterActive: "{{count}} active", // en / {{count}} 项已筛 zh
```

Keep `Dict` types in sync (zh-CN is source of `Dict` shape).

- [ ] **Step 2: Write failing test**

```tsx
import { fireEvent, render, screen } from "@testing-library/react";
import { App, ConfigProvider } from "antd";
import { describe, expect, it, vi } from "vitest";
import { ActionOverflow } from "../../src/layout/compact/ActionOverflow";

function renderOverflow(compact: boolean) {
  const onCreate = vi.fn();
  const onExport = vi.fn();
  render(
    <ConfigProvider>
      <App>
        <ActionOverflow
          compact={compact}
          actions={[
            { key: "create", priority: "primary", label: "New", onClick: onCreate },
            { key: "export", priority: "secondary", label: "Export", onClick: onExport },
          ]}
          moreLabel="More"
        />
      </App>
    </ConfigProvider>,
  );
  return { onCreate, onExport };
}

describe("ActionOverflow", () => {
  it("shows secondary inline on desktop", () => {
    renderOverflow(false);
    expect(screen.getByRole("button", { name: "New" })).toBeTruthy();
    expect(screen.getByRole("button", { name: "Export" })).toBeTruthy();
  });

  it("folds secondary into More on compact", async () => {
    const { onExport } = renderOverflow(true);
    expect(screen.getByRole("button", { name: "New" })).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Export" })).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "More" }));
    fireEvent.click(await screen.findByText("Export"));
    expect(onExport).toHaveBeenCalled();
  });
});
```

- [ ] **Step 3: Run test — expect FAIL**

Run: `pnpm -C apps/forge-admin/web exec vitest run tests/layout/action-overflow.test.tsx`

- [ ] **Step 4: Implement `ActionOverflow`**

Use Ant Design `Button`, `Dropdown`, `Space`. For `node` actions, render `node` inline when not folded; when folded, use menu item `onClick` that programmatically clicks a hidden trigger only if needed—prefer converting Upload actions to `onClick` openers at call site. Minimal menu mapping:

```tsx
// Pseudocode structure — implement fully in file
const inline = actions.filter((a) =>
  a.priority === "primary" || (!compact && a.priority === "secondary"),
);
const folded = actions.filter((a) => !inline.includes(a));
// render inline buttons; Dropdown menu from folded (skip entries that only have node without onClick — caller must supply onClick for folded path)
```

Export from `index.ts`.

- [ ] **Step 5: Run test — expect PASS**

- [ ] **Step 6: Commit (optional)**

```bash
git add apps/forge-admin/web/src/layout/compact/ActionOverflow.tsx \
  apps/forge-admin/web/src/layout/compact/index.ts \
  apps/forge-admin/web/src/admin/shell/i18n/en-US.ts \
  apps/forge-admin/web/src/admin/shell/i18n/zh-CN.ts \
  apps/forge-admin/web/tests/layout/action-overflow.test.tsx
git commit -m "$(cat <<'EOF'
feat(admin-web): add ActionOverflow for compact toolbars

EOF
)"
```

---

### Task 3: `OverlayShell` + compact CSS foundation

**Files:**
- Create: `apps/forge-admin/web/src/layout/compact/OverlayShell.tsx`
- Create: `apps/forge-admin/web/src/layout/compact/compact.css`
- Modify: `apps/forge-admin/web/src/styles.css` (import compact.css)
- Modify: `apps/forge-admin/web/src/styles/dialogs.css` (safe-area; keep max-width rules consistent)
- Modify: `apps/forge-admin/web/src/layout/compact/index.ts`
- Test: `apps/forge-admin/web/tests/layout/overlay-shell.test.tsx`

**Interfaces:**
- Produces:

```tsx
export function OverlayShell(props: {
  compact: boolean;
  kind: "form" | "detail" | "confirm" | "sheet";
  open: boolean;
  title: React.ReactNode;
  onClose: () => void;
  /** desktop width from DIALOG_WIDTHS */
  width?: number | string;
  children: React.ReactNode;
  footer?: React.ReactNode;
  confirmLoading?: boolean;
  destroyOnClose?: boolean;
  forceRender?: boolean;
}): JSX.Element;
```

Rules:
- `confirm` → always `Modal` (narrow max width on compact).
- `form` | `detail` | `sheet` → `Drawer`; when `compact`, `width="100vw"`, className `fa-overlay-shell is-compact`, footer in `drawer.footer` with sticky safe-area class `fa-overlay-footer`.

- [ ] **Step 1: Write failing test** — assert compact form renders dialog/drawer with full-width class (query `.fa-overlay-shell.is-compact` or role="dialog").

- [ ] **Step 2: Implement OverlayShell + CSS**

`compact.css` must include at least:

```css
.fa-overlay-shell.is-compact.ant-drawer .ant-drawer-content-wrapper {
  width: 100vw !important;
  max-width: 100vw;
}

.fa-overlay-footer {
  position: sticky;
  bottom: 0;
  padding-bottom: max(12px, env(safe-area-inset-bottom));
  background: var(--fa-card-bg);
  border-top: 1px solid var(--fa-border);
}

.fa-shell {
  overflow-x: clip;
}

.fa-page-body {
  padding-left: max(var(--fa-space-3), env(safe-area-inset-left));
  padding-right: max(var(--fa-space-3), env(safe-area-inset-right));
}

@media (max-width: 768px) {
  .fa-multi-tabs .ant-tabs-tab-remove {
    opacity: 1 !important;
  }

  .fa-tab-label {
    max-width: 96px;
  }
}
```

Import in `styles.css` after `responsive.css`.

- [ ] **Step 3: Tests pass + `pnpm -C apps/forge-admin/web typecheck`**

- [ ] **Step 4: Commit (optional)**

---

### Task 4: Shell wiring — AdminLayout + HeaderActions

**Files:**
- Modify: `apps/forge-admin/web/src/layout/AdminLayout.tsx`
- Modify: `apps/forge-admin/web/src/layout/HeaderActions.tsx`
- Modify: `apps/forge-admin/web/tests/a11y/controls.test.tsx`

**Interfaces:**
- Consumes: `useCompactLayout`
- AdminLayout: set ProLayout `breakpoint="lg"` (or controlled collapse consistent with compact); on `menuItemRender` navigate success when compact, call `onCollapse(true)` / close mobile sider.
- HeaderActions: accept optional `compact?: boolean` (default from hook). When compact, hide desktop-only icon buttons (fullscreen stays hidden); ensure user `Dropdown` contains profile, assistant (if path), settings, lock, logout. Language switcher: if it crowds the bar, move into user menu on compact only.

- [ ] **Step 1: Extend a11y test with a compact case**

```tsx
it("keeps settings/lock/assistant reachable from the user menu when compact", async () => {
  render(
    <MemoryRouter>
      <I18nextProvider i18n={i18n}>
        <ConfigProvider>
          <App>
            <HeaderActions
              compact
              assistantPath="/ops/assistant"
              onOpenCommand={() => undefined}
              onOpenSettings={() => undefined}
            />
          </App>
        </ConfigProvider>
      </I18nextProvider>
    </MemoryRouter>,
  );
  // open user chip menu
  await userEvent.click(screen.getByRole("button", { name: i18n.t("layout.profile") }));
  expect(await screen.findByText(i18n.t("layout.settings"))).toBeTruthy();
  expect(screen.getByText(i18n.t("lock.action"))).toBeTruthy();
  expect(screen.getByText(i18n.t("assistant.title"))).toBeTruthy();
  expect(screen.queryByRole("button", { name: i18n.t("layout.fullscreen") })).toBeNull();
});
```

Keep existing desktop a11y test green (pass `compact={false}` explicitly if hook would flaky-match).

- [ ] **Step 2: Implement HeaderActions compact prop + menu items**

- [ ] **Step 3: AdminLayout — import hook; pass `compact` into HeaderActions (both side topbar and `actionsRender`); after navigate in `menuItemRender`, if compact then `onCollapse(true)`.

- [ ] **Step 4: Run `pnpm -C apps/forge-admin/web exec vitest run tests/a11y/controls.test.tsx` — PASS

- [ ] **Step 5: Commit (optional)**

---

### Task 5: MultiTabs compact behavior

**Files:**
- Modify: `apps/forge-admin/web/src/layout/MultiTabs.tsx`
- Modify: `apps/forge-admin/web/src/styles/shell.css` / `compact.css` as needed
- Test: `apps/forge-admin/web/tests/layout/multi-tabs-compact.test.tsx` (behavior-focused; mock tab context)

**Interfaces:**
- Consumes: `useCompactLayout`
- When `compact`:
  - Add `PointerSensor` or raise `MouseSensor` distance to `≥ 20`; add `TouchSensor` with `delay: 250`, `tolerance: 8` so horizontal swipe scrolls tabs.
  - On `active` change, `document.querySelector('.ant-tabs-tab-active')?.scrollIntoView({ inline: 'nearest', block: 'nearest' })`.
  - Ensure tab tools Dropdown remains the parity path for close left/right/others/all (already present).
- CSS: tab strip `overflow-x: auto; overscroll-behavior-x: contain;`.

- [ ] **Step 1: Write a unit test** that mounts MultiTabs with a fake `useTabs` mock (vi.mock `../tab-context`) with 3 tabs and asserts the more/actions control exists (`tabs.actions`).

- [ ] **Step 2: Implement sensor + scrollIntoView + CSS**

- [ ] **Step 3: Tests pass**

- [ ] **Step 4: Commit (optional)**

---

### Task 6: `FilterSurface`

**Files:**
- Create: `apps/forge-admin/web/src/layout/compact/FilterSurface.tsx`
- Modify: `apps/forge-admin/web/src/layout/compact/index.ts`
- Test: `apps/forge-admin/web/tests/layout/filter-surface.test.tsx`

**Interfaces:**

```tsx
export function FilterSurface(props: {
  compact: boolean;
  activeCount: number;
  title?: React.ReactNode;
  children: React.ReactNode; // filter fields
  onApply: () => void;
  onReset: () => void;
  /** When !compact, render children inline (caller may pass null and keep ProTable search). */
  inline?: boolean;
}): JSX.Element | null;
```

Compact UI: Button `common.filters` + Badge `activeCount`; Drawer with children; footer Apply (`common.apply` / `common.searchAction`) + Reset (`common.reset`).

When `!compact`, return `null` (ProTable search remains source of truth on desktop for this task).

- [ ] **Step 1: Failing test** — compact opens drawer, Apply calls `onApply`.

- [ ] **Step 2: Implement FilterSurface**

- [ ] **Step 3: PASS + export**

- [ ] **Step 4: Commit (optional)**

---

### Task 7: `ResourceListBody` card list

**Files:**
- Create: `apps/forge-admin/web/src/layout/compact/ResourceListBody.tsx`
- Create styles in `compact.css` (`.fa-resource-card`, `.fa-resource-card-actions`, `.fa-batch-bar`)
- Test: `apps/forge-admin/web/tests/layout/resource-list-body.test.tsx`

**Interfaces:**

```tsx
export type ResourceCardField = {
  key: string;
  label: React.ReactNode;
  value: React.ReactNode;
  role?: "title" | "meta" | "field";
};

export function ResourceListBody<Row extends Record<string, unknown>>(props: {
  rowKey: (row: Row) => string;
  rows: Row[];
  loading?: boolean;
  empty?: React.ReactNode;
  fieldsForRow: (row: Row) => ResourceCardField[];
  actionsForRow?: (row: Row) => React.ReactNode;
  selectable?: boolean;
  selectedKeys?: string[];
  onSelectChange?: (keys: string[]) => void;
  batchBar?: React.ReactNode;
}): JSX.Element;
```

- Title field = first `role:"title"` or first field.
- Meta = `role:"meta"`.
- Remaining as label/value grid.
- Selection checkbox on the left when `selectable`.
- Sticky `batchBar` at bottom when provided and selection non-empty.

- [ ] **Step 1: Failing test** with 1 row, title/meta, select toggles `onSelectChange`.

- [ ] **Step 2: Implement component + CSS**

- [ ] **Step 3: PASS**

- [ ] **Step 4: Commit (optional)**

---

### Task 8: Wire shared CRUD page

**Files:**
- Modify: `apps/forge-admin/web/src/pages/crud-page.tsx` (large — extract local helpers to `src/pages/crud/` only if needed for reviewability: `crud-toolbar.tsx`, `crud-form-overlay.tsx`)
- Modify: `apps/forge-admin/web/src/styles/responsive.css` — keep `.fa-responsive-table` as **fallback** for non-CRUD tables; document in comment that CRUD compact primary path is `ResourceListBody`

**Interfaces:**
- Consumes: all compact primitives + existing list/request logic.

Behavior matrix:

| Surface | `!compact` | `compact` |
|---------|------------|-----------|
| Search | ProTable `search` as today | `search={false}` + `FilterSurface` hosting the same filter fields / apply → `actionRef.reload` with form values |
| Toolbar | `ActionOverflow compact={false}` (secondary inline) | primary create (+ batch when selected); export/import/recycle/views secondary → More |
| List | ProTable table | Hide table body via rendering `ResourceListBody` below a headless data hook **or** dual-render: keep ProTable `request` by using ProTable with `tableViewRender` / custom `tableRender` if available; if ProTable cannot omit table cleanly, split data fetch into shared loader and feed both (prefer minimal churn: use `tableRender` to replace table element on compact) |
| Form | existing Modal/Drawer widths | `OverlayShell kind="form"` full screen + footer Save/Cancel |
| Detail / recycle drawers | existing | `OverlayShell` full width |

Concrete list approach (**locked by review amendment #2**):

1. Try ProTable `tableViewRender={(view, defaultDom) => (compact ? cardBody : defaultDom)}` if the installed `@ant-design/pro-table` typings include it.
2. Otherwise **controlled dual-path**: shared `loadList(params)` used by ProTable `request` on desktop; on compact, skip ProTable body and render `ActionOverflow` + `FilterSurface` + `ResourceListBody` + `Pagination` driven by `listRows`/`listTotal`/`listLoading` state filled by the same loader. Keep `actionRef.reload` working by exposing `reload()` that re-invokes the loader.

Map visible columns to `fieldsForRow` using existing `columnLabel` + `renderCell`. First data column → `title`; status-like keys (`status`, `enabled`) → `meta`.

Batch bar: when `selected.length > 0`, show sticky bar with `t("common.selected")` + batch delete button.

- [ ] **Step 1: Implement toolbar via ActionOverflow** (no behavior change on desktop)

- [ ] **Step 2: Desktop smoke** — `pnpm -C apps/forge-admin/web typecheck`

- [ ] **Step 3: Compact FilterSurface + search disabled on compact**

- [ ] **Step 4: Compact ResourceListBody via `tableRender`**

- [ ] **Step 5: Form/detail OverlayShell**

- [ ] **Step 6: Add focused test** `tests/pages/crud-compact-wiring.test.tsx` that mocks resource + client lightly **or** asserts ActionOverflow/FilterSurface import usage with a shallow render if full CRUD mount is too heavy. Minimum: export a pure helper `buildOverflowActions(...)` tested with vitest if component mount is brittle.

Suggested extract for testability:

```ts
// inside crud-page or crud/toolbar-actions.ts
export function buildCrudOverflowActions(input: {
  compact: boolean;
  allowCreate: boolean;
  allowDelete: boolean;
  excel: boolean;
  softDelete: boolean;
  selectedCount: number;
  // handlers...
}): OverflowAction[];
```

Unit test priorities and folding without mounting ProTable.

- [ ] **Step 7: Commit (optional)**

---

### Task 9: Specialty pages + shell polish

**Files:**
- Modify: `apps/forge-admin/web/src/styles/dictionaries.css` (stack panes ≤768)
- Modify: `apps/forge-admin/web/src/styles/dashboard.css` (confirm single column; touch targets)
- Modify: `apps/forge-admin/web/src/layout/SettingsDrawer.tsx` / `CommandPalette.tsx` — full viewport width/height classes on compact (`useCompactLayout`)
- Modify: `apps/forge-admin/web/src/styles/responsive.css` — remove contradictions with `compact.css`; do not delete login/dashboard rules

- [ ] **Step 1: SettingsDrawer width** `compact ? "100vw" : DIALOG_WIDTHS.settings`

- [ ] **Step 2: CommandPalette** — ensure panel uses `max-width: 100vw` and max-height with safe area (CSS class `fa-command-compact`)

- [ ] **Step 3: Dict / dashboard media checks**

- [ ] **Step 4: `pnpm -C apps/forge-admin/web lint` + `typecheck` + `test`**

Expected: all green (update any snapshots/assertions broken by HeaderActions).

- [ ] **Step 5: Commit (optional)**

---

### Task 10: Manual acceptance evidence

**Files:**
- Optionally append a short checklist result under `docs/superpowers/baselines/` only if the user wants lasting evidence; otherwise keep notes in the PR/chat.

- [ ] **Step 1: Run stack** (if available): API + `pnpm -C apps/forge-admin/web dev`

- [ ] **Step 2: Chrome DevTools 390×844**

Checklist from spec §8:

1. No page-level horizontal overflow on dashboard + users list
2. Menu drawer opens; navigate to Users; drawer closes
3. Open ≥3 tabs; swipe; close one; Close others from tools
4. Filters drawer apply/reset + badge count
5. Create opens full-screen overlay; save works
6. More menu exposes export/import/recycle when capabilities exist
7. Desktop ≥1200px: toolbar still shows Export inline; dialogs not forced full-screen

- [ ] **Step 3: Run** `node scripts/check-admin-frontends.mjs`

- [ ] **Step 4: Hand off summary** of files changed + residual risks (keyboard visualViewport gaps, tree-table fallback)

---

## Spec coverage self-review

| Spec section | Task(s) |
|--------------|---------|
| §5 primitives | 1–3, 6–7 |
| §6.1 shell | 4–5, 9 |
| §6.2 list/filter/toolbar | 2, 6–8 |
| §6.3 forms/overlays | 3, 8–9 |
| §6.4 specialty | 9 |
| §7 refactor permission | 8 extracts allowed |
| §8 acceptance | 10 + automated tests 1–8 |
| Fullscreen desktop-only | 4 |
| Safe area / dvh / overscroll | 3, 5, 9 |
| No feature deletion | 2, 6, 8 Overflow parity |

## Placeholder / consistency scan

- Hook name: `useCompactLayout` everywhere.
- Overflow type: `OverflowAction` / `ActionPriority` as in Task 2.
- Overlay kinds: `form | detail | confirm | sheet` as in Task 3.
- i18n: `common.filters`, `common.filterActive`, `common.more`, `common.apply`, `common.reset`.

---

## Execution handoff

Plan saved to `docs/superpowers/plans/2026-12-07-admin-mobile-adapt.md`.

**Two execution options:**

1. **Subagent-Driven (recommended)** — fresh subagent per task, review between tasks  
2. **Inline Execution** — execute tasks in this session with checkpoints  

Which approach?
