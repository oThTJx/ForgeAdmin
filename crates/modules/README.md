---
audience: developer
status: active
title: Modules
---

# Modules

First-class Forge modules (`forge.module.*`). Hosts assemble them via Profile → Bundle → `ModuleApp`.
`module_kind` / `hosts` live only on `ModuleDescriptor` (ADR-030); tooling reads them via
`cargo run -p forge-admin-server --bin export-module-catalog --all-features`.

Layout: `crates/modules/<kind>/forge-module-*` where `<kind>` ∈
`{platform,app,hosted,internal}` mirrors `ModuleKind` (navigation + CI gate
projection — not a second packaging taxonomy). Package names stay
`forge-module-*`. Enforced by `node scripts/check-module-layout.mjs` (L1–L6).

| Crate (Cargo name) | Path | Module id | Kind | Notes |
|--------------------|------|-----------|------|-------|
| `forge-module-system` | `crates/modules/platform/forge-module-system` | `forge.module.system` | Platform | Auth, catalog, menus, users |
| `forge-module-task` | `crates/modules/platform/forge-module-task` | `forge.module.task` | Platform | Jobs / schedules |
| `forge-module-storage` | `crates/modules/platform/forge-module-storage` | `forge.module.storage` | Platform | Object storage |
| `forge-module-messaging` | `crates/modules/platform/forge-module-messaging` | `forge.module.messaging` | Platform | Messaging |
| `forge-module-messaging-business` | `crates/modules/hosted/forge-module-messaging-business` | `forge.module.messaging_business` | Hosted | Business SMS/email outbound |
| `forge-module-integrations` | `crates/modules/hosted/forge-module-integrations` | `forge.module.integrations` | Hosted | Integrations |
| `forge-module-payment` | `crates/modules/hosted/forge-module-payment` | `forge.module.payment` | Hosted | Payment |
| `forge-module-ai` | `crates/modules/hosted/forge-module-ai` | `forge.module.ai` | Hosted | Model gateway |
| `forge-module-assistant` | `crates/modules/platform/forge-module-assistant` | `forge.module.assistant` | Platform | Operator/customer assistant |
| `forge-module-member` | `crates/modules/platform/forge-module-member` | `forge.module.member` | Platform | C-end member identity |
| `forge-module-settings` | `crates/modules/platform/forge-module-settings` | `forge.module.settings` | Platform | Typed settings |
| `forge-module-mall` | `crates/modules/app/forge-module-mall` | `forge.module.mall` | App | Commerce |
| `forge-module-mall-api` | `crates/modules/app/forge-module-mall-api` | (contract) | — | Mall event payloads / seams |
| `forge-module-cms` | `crates/modules/app/forge-module-cms` | `forge.module.cms` | App | Content |
| `forge-module-crm` | `crates/modules/app/forge-module-crm` | `forge.module.crm` | App | CRM |
| `forge-module-distribution` | `crates/modules/hosted/forge-module-distribution` | `forge.module.distribution` | Hosted | Host: `forge.module.mall` |
| `forge-module-health` | `crates/modules/internal/forge-module-health` | `forge.module.health` | Internal | Non-Admin profile |
| `forge-module-worker` | `crates/modules/internal/forge-module-worker` | `forge.module.worker` | Internal | Non-Admin profile |
| `forge-module-case-analysis` | `crates/modules/internal/forge-module-case-analysis` | `forge.module.case_analysis` | Internal | Optional proof tracer |

Contribute only via `Module::register` → Contribution slots. Do not export public
`menu_seeds` / `permission_codes` / `*routes` / `audit_resources` for host assembly.

Do not put product-only UI here. Do not revive `Extension*` or `plugins/` /
`forge-plugin-*`. A `Hosted` **kind** is still a first-class Module (compile-time
host requirement); kind directories are only a layout mirror of `ModuleKind`.
