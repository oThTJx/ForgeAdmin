# Platform contracts

Source of truth for public contract levels and allowed dependency edges.
Stability grades for the `0.1.x` line also appear in [`STABILITY.md`](STABILITY.md).
Composition model: [`ADR-021`](ADR/021-module-bundle-profile.md).

## Contract ownership

| Crate | Owns |
|-------|------|
| `forge-contracts` | Versioned DTOs, schemas, query plans, authz outcomes, job/agent wire shapes |
| `forge-kernel` | Module lifecycle, DI, Contribution, Seam descriptor fields, process roles |
| `forge-compose` | Bundle/Profile TOML, patch-by-id, seam preflight |
| Runtime crates (`forge-web`, `forge-data`, `forge-auth`, …) | Implement contracts; may re-export stable types for convenience |
| `crates/modules/*` | First-class Modules contributing menus/routes/resources/permissions |
| `forge-config` | Multi-source typed config, `SecretString`, schema validation |
| `forge-testkit` | In-memory `TestApp` / `TestClock` / `TestTrace` (+ optional memory providers) |

## Contract levels

Every public item is classified as:

- **Stable:** semver compatibility guaranteed.
- **Beta:** usable, may change with migration notes.
- **Experimental:** no compatibility guarantee.
- **Internal:** not for external use.

Stable items use `#[non_exhaustive]` where adding fields is expected. Data
formats use explicit schema versions. Public error codes are stable identifiers,
while human-readable messages may change.

## Module / Profile composition

Hosts resolve `profile.toml` + `bundles/*.bundle.toml` via `forge_compose`, then
instantiate Modules into `ModuleApp`. Modules declare `provides` / `requires`
Seams on `ModuleDescriptor`; preflight rejects duplicates and missing providers
before side effects.

There is no Extension worldview (`forge-extension-*` deleted).

## Schema versions (independent)

- Admin resource specification (`ADMIN_SPEC_VERSION` Stable v1; see `docs/STABILITY.md`)
- Agent run-state format
- Job envelope format
- Query plan wire format
- OpenTelemetry event schema
- Migration manifest
- Profile / Bundle TOML (compose)

## Dependency policy (CI)

`scripts/check-dep-edges.ps1` / `scripts/check-dep-edges.sh` reject at least:

| Package | Must not depend on |
|---------|--------------------|
| `forge-contracts` | Any Forge runtime / adapter / application / module host crate; DB drivers; UI frameworks |
| `forge-kernel` | Adapters, capability runtimes, applications |
| `forge-compose` | Admin modules, host apps, heavy runtimes beyond kernel |
| `forge-module-system` / `task` / `storage` | Sample business modules (`orders` / `crm`), deleted `forge-extension-*` |
| Minimal profiles (`api-minimal` / `worker`) | Admin/Agent product wiring (feature-trim + profile selection) |
| Any local package | `forge-extension-api` / `host` / `remote` / `testkit` |

Hard edges ignore optional / dev / build dependencies.
