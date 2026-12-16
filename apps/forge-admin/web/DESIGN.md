---
audience: design
status: active
title: Forge Admin Design System
---

# Forge Admin Design System

## Mode

Operate. The interface should disappear into administration work: clear
hierarchy, dense but readable data, restrained color, and stable interaction
patterns.

## Scene

Operators at bright office desks scanning tables and forms for hours; night
on-call staff may switch to dark mode. Default is light canvas with a classic
dark navy sidebar for focus.

## Visual Direction

FastAPI Admin-class token discipline with a warm ember accent, warm paper
neutrals, and a graphite navigation rail. Surfaces stay calm and operational;
the accent is used for primary action, selection, and focus. Avoid gradient
text, glow halos, decorative glass, developer-facing chrome, and ornamental
motion.

## Color strategy

Restrained. Accent ≤10% of the surface (primary actions, selection, focus).

## Tokens

Source of truth: `src/styles/tokens.css` (CSS custom properties).

| Role | Light | Dark |
|------|-------|------|
| Brand / primary | `oklch(57% 0.14 43)` | same, contrast-adjusted at runtime |
| Canvas | `oklch(94.5% 0.018 91)` | `oklch(18% 0.014 220)` |
| Card / surface | `oklch(98.3% 0.01 91)` | `oklch(24% 0.014 220)` |
| Border | `oklch(88% 0.025 88)` | `oklch(31% 0.015 220)` |
| Text primary | `oklch(25% 0.018 220)` | `oklch(92% 0.012 90)` |
| Text muted | `oklch(45% 0.016 88)` | `oklch(73% 0.014 88)` |
| Navigation rail | `oklch(24% 0.02 218)` | `oklch(16.5% 0.014 220)` |
| Table header | `oklch(96.5% 0.014 91)` | `oklch(22% 0.014 220)` |

### Scales

- Space: 4 / 8 / 12 / 16 / 20 / 24
- Radius: 3 / 4 / 8 / 12 / pill
- Type: 12 / 13 / 14 / 16 / 20 / 24
- Control height: 24 / 32 / 40 (compact 28 / 36)
- Layout: page padding 18–28, header 60, sider 236, table row 40 / header 44
- Shadow: card / pop / modal (light + dark variants)
- Motion: 150–220ms, ease-out only, state changes only

## Typography

Product sans stack: Segoe UI Variable → Segoe UI → PingFang SC →
Microsoft YaHei → system-ui. Use the local platform stack for deterministic
rendering and no render-blocking font request. One family for labels, data,
buttons, and headings.

## Information Architecture

- Workbench
- Business operations: orders, members, CRM, messaging
- Identity & access: users, roles, menus, departments, dictionaries, parameters
- Platform operations: jobs, files, integrations, AI configuration
- Monitoring: sessions, login logs, audit, server health

AI Assistant is a global utility reachable from the header and command palette,
not a peer of business modules. Profile remains in the account menu.

## Layout

- Side / top / mix navigation (ProLayout).
- Sidebar schemes: classic dark (default) or minimal light.
- Sticky breadcrumb header + multi-tabs.
- A compact copyright footer closes the content column and links to the MIT
  license.
- Tabs keep the active route in view, scroll horizontally with the wheel, and
  close with middle-click when closable. React Activity preserves page state
  and pauses hidden-page effects; each tab owns and restores its own scroll
  position.
- Page body inset uses token page padding.
- Tables own the main task surface; cards group related panels, not every metric.
- Data pages fill the remaining content viewport when rows are few and grow
  naturally when rows exceed it. Only horizontal overflow remains local to a
  table; the copyright footer closes the bottom of the content column.
- Forms use a ~560px drawer with a single column on narrow screens.
- At narrow widths tables become labelled record cards rather than leaving only
  the operation column visible.
- Narrow navigation falls back to a side drawer without overwriting the
  operator's saved desktop navigation mode.

## Components

### Button tiers

Three painted roles — never invent a fourth:

| Tier | When | Ant Design props |
|------|------|------------------|
| Primary | Exactly **one** call-to-action per visible toolbar | `type="primary"` |
| Row / inline | Table and tree operation columns | `type="link"` + `size="small"` + visible text label (icons alone are forbidden) |
| Destructive | Delete / discard / revoke | `danger` on `default` or `link` — **never** `type="primary"` |

`priority: "primary"` in overflow action metadata means “keep this inline”.
Destructive overflow actions use `priority: "secondary"` + `danger: true`; the
overflow renderer refuses to paint `danger` as a primary fill even if a caller
mistakenly sets both.

- One primary action per toolbar.
- Table row actions remain text-labeled.
- Record details and audit history open in a consistent detail drawer.
- Filters are explicit field controls.
- Appearance settings are grouped into appearance, layout, and preference tabs
  so operators do not scan one long drawer.
- Permission pickers show human labels first and codes as secondary metadata.
- Menu component keys are selected from the registered component manifest.
- Destructive actions use danger styling and confirmation.
- Loading, disabled, empty, error, conflict, and partial-success states required.
- Initial data uses skeleton content, never false empty/zero values. A
  non-silent page or filter request shows a delayed loading overlay; background
  polling remains visually quiet.
- Keyboard focus uses a visible 2px primary outline.

## Directory (frontend UI)

```text
apps/forge-admin/web/src/
  styles/tokens.css   # design tokens
  styles.css          # ordered imports + base primitives
  styles/*.css        # shell, tables, dashboard, forms, auth, responsive
  app/                # bootstrap, AuthProvider, routes
  layout/             # Admin shell (layout, header, tabs, settings)
  ui/                 # shared UI (CRUD surfaces, SlotRenderer, widgets)
  runtime/            # registry, manifest, query-client, tabs
  core/               # http, auth, resources, i18n, CRUD hooks
  modules/            # one page per dir: <domain>/<page>/{meta.ts,page.tsx}
  spec/               # admin-schema contract
```

Keep product layers `app → layout → ui → runtime → core → spec` with pages in
`modules/`. Enforce with `pnpm run check:layers`. Do not revive root
`packages/`, `src/pages`, `src/admin`, or extra `web-*` shells.

Spacing, type, radius, colour literals, and one-primary-per-toolbar are
enforced by `pnpm run check:design` (error mode; baseline is zero).

## Accessibility

- Normal text contrast ≥ 4.5:1; large text / control boundaries ≥ 3:1.
- Interactive targets prefer 32–44px (min 24px).
- Login and navigation work keyboard-only.
- Motion must not gate focus, reading, or task completion.
