# ADR-021: Module / Bundle / Profile (DeepSeek Harness–aligned composition)

Status: Accepted  
Date: 2026-12-03

## Context

DeepSeek Harness composes a process from Cordis plugins via Profile → ordered Bundles → patch-by-id, with service-driven activation and no privileged product core. Forge already had `Module` + DI but kept a dual worldview (`capabilities` vs `Extension*`) and a hand-wired `host.rs` that bypassed module contributions.

## Decision

1. **Single vocabulary**: Module, Bundle, Profile, Seam, Contribution.  
2. **No Extension worldview**: delete `forge-extension-*`, `Extension` trait, `ExtensionHost`, and `apps/*/extensions`. Business packages are Modules.  
3. **Bundle** = TOML data under `bundles/`; **Profile** = thin `apps/*` host + `profile.toml`.  
4. **Host assembly** only: resolve profile → instantiate modules → `ModuleApp`. No seed/route/permission free-function bypass for hosts.  
5. **Breaking cutover**: no dual-read compatibility layer.

## Consequences

- `crates/capabilities/` renames to `crates/modules/`.  
- Cargo package names may remain `forge-admin-*` for continuity; module **ids** are
  `forge.module.*` and ownership path is `crates/modules/` only.  
- Standards/CI forbid Extension symbols, public seed/route assembly bypasses, and `plugins/` paths.  
- Additional profiles (`api-minimal`, `worker`) prove the base is not Admin-only.
