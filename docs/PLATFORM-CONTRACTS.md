# Platform contracts

Source of truth for public contract levels, extension API compatibility, and
allowed dependency edges. Design detail:
[`superpowers/specs/2026-12-01-forge-platform-foundation-design.md`](superpowers/specs/2026-12-01-forge-platform-foundation-design.md)
§9–§10. Stability grades for the `0.1.x` line also appear in
[`STABILITY.md`](STABILITY.md).

## Contract ownership

| Crate | Owns |
|-------|------|
| `forge-contracts` | Versioned DTOs, schemas, query plans, authz outcomes, job/agent wire shapes, stable extension-facing traits |
| `forge-kernel` | Module lifecycle, DI, config error/`Validate`, process roles |
| `forge-extension-api` | Extension manifest (`forge.extension/v1`), contribution descriptors, preflight, `Extension` trait |
| Runtime crates (`forge-web`, `forge-data`, `forge-auth`, …) | Implement contracts; may re-export stable types for convenience |
| `forge-config` | Multi-source typed config, `SecretString`, schema validation |
| `forge-testkit` | In-memory `TestApp` / `TestClock` / `TestTrace` (+ optional memory providers) |

`forge-extension-api` may depend on `forge-contracts` and `forge-kernel`. It must
not depend on Admin, Data, Jobs, Agent runtime crates, capability modules, or
host applications.

## Contract levels

Every public item is classified as:

- **Stable:** semver compatibility guaranteed.
- **Beta:** usable, may change with migration notes.
- **Experimental:** no compatibility guarantee.
- **Internal:** not for external use.

Stable items use `#[non_exhaustive]` where adding fields is expected. Data
formats use explicit schema versions. Public error codes are stable identifiers,
while human-readable messages may change.

## Extension API version

Extensions declare a platform API range:

```text
forge-api >= 1.0, < 2.0
```

Encoded on the manifest as `ApiVersionRange` (`forge_extension_api::manifest`).
The host rejects incompatible extensions in preflight
(`ExtensionPreflight` / `ExtensionHost::preflight`) **before** registration or
side effects.

Manifest schema id: `forge.extension/v1`
(`EXTENSION_MANIFEST_SCHEMA_VERSION` in `crates/extensions/forge-extension-api/src/manifest.rs`).

## Schema versions (independent)

- Extension manifest schema
- Admin resource specification (`ADMIN_SPEC_VERSION` Stable v1; see `docs/STABILITY.md`)
- Agent run-state format
- Job envelope format
- Query plan wire format
- OpenTelemetry event schema
- Migration manifest

## Dependency policy (CI)

`scripts/check-dep-edges.ps1` / `scripts/check-dep-edges.sh` reject at least:

| Package | Must not depend on |
|---------|--------------------|
| `forge-contracts` | Any Forge runtime / adapter / application / capability / extension-host crate; DB drivers; UI frameworks |
| `forge-kernel` | Adapters, capability runtimes, extension infra, applications |
| `forge-extension-api` | `forge-data`, `forge-jobs`, `forge-agent`, capability modules, host apps / sample extensions |
| `forge-admin-system` / `task` / `storage` | `forge-extension-api`, `forge-extension-host`, business extensions |

Hard edges ignore optional / dev / build dependencies.
