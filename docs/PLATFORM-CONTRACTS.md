# Platform contracts

Source of truth for public contract levels, plugin API compatibility, and
allowed dependency edges. Design detail:
[`superpowers/specs/2026-12-01-forge-platform-foundation-design.md`](superpowers/specs/2026-12-01-forge-platform-foundation-design.md)
§9–§10. Stability grades for the `0.1.x` line also appear in
[`STABILITY.md`](STABILITY.md).

## Contract ownership

| Crate | Owns |
|-------|------|
| `forge-contracts` | Versioned DTOs, schemas, query plans, authz outcomes, job/agent wire shapes, stable plugin-facing traits |
| `forge-kernel` | Module lifecycle, DI, config error/`Validate`, process roles |
| `forge-plugin-api` | Plugin manifest (`forge.plugin/v1`), contribution descriptors, preflight |
| Runtime crates (`forge-web`, `forge-data`, `forge-auth`, …) | Implement contracts; may re-export stable types for convenience |
| `forge-config` | Multi-source typed config, `SecretString`, schema validation |
| `forge-testkit` | In-memory `TestApp` / `TestClock` / `TestTrace` (+ optional memory providers) |

`forge-plugin-api` may depend on `forge-contracts`, `forge-kernel`, and
transport-neutral contract modules. It must not depend on Admin, Data, Jobs, or
Agent **runtime implementation** crates. Today it still links
`forge-admin-runtime` / `forge-web` for the legacy contribution bag; Plan 03
moves Admin specs into `forge-contracts` and removes those edges.

## Contract levels

Every public item is classified as:

- **Stable:** semver compatibility guaranteed.
- **Beta:** usable, may change with migration notes.
- **Experimental:** no compatibility guarantee.
- **Internal:** not for external use.

Stable items use `#[non_exhaustive]` where adding fields is expected. Data
formats use explicit schema versions. Public error codes are stable identifiers,
while human-readable messages may change.

## Plugin API version

Plugins declare a platform API range:

```text
forge-api >= 1.0, < 2.0
```

Encoded on the manifest as `ApiVersionRange` (`forge_plugin_api::manifest`).
The host rejects incompatible plugins in preflight
(`PluginPreflight::register`) **before** registration or side effects. A plugin
cannot rely on Rust ABI compatibility for remote deployment.

Manifest schema id: `forge.plugin/v1`
(`PLUGIN_MANIFEST_SCHEMA_VERSION` in `crates/plugins/forge-plugin-api/src/manifest.rs`).

## Schema versions (independent)

- Plugin manifest schema
- Admin resource specification
- Agent run-state format
- Job envelope format
- Query plan wire format
- OpenTelemetry event schema
- Migration manifest

## Dependency policy (CI)

`scripts/check-dep-edges.ps1` / `scripts/check-dep-edges.sh` reject at least:

| Package | Must not depend on |
|---------|--------------------|
| `forge-contracts` | Any Forge runtime / adapter / application / plugin crate; DB drivers (`sqlx`, `redis`, …); UI frameworks |
| `forge-kernel` | Adapters, capability runtimes, plugins, applications |
| `forge-plugin-api` | `forge-data`, `forge-jobs`, `forge-agent`, host apps / sample plugins (Admin/Web runtime edges removed in Plan 03) |

Hard edges ignore optional / dev / build dependencies.
