# ADR-024: Host thinness budget

**Status:** Accepted  
**Date:** 2026-12-07  
**Depends on:** ADR-021, ADR-023

## Decision

Profile hosts under `apps/*/server` orchestrate composition. Soft budgets:

- `src/wiring/*.rs`: prefer ≤ 400 lines; exceptions require allowlist + reason.
- OpenAPI lives under `src/openapi/**/*.rs` shards (nested domain dirs allowed); prefer ≤ 800 lines per shard.
- Admin CRUD OpenAPI paths are harvested from `AdminResourceContribution` only.

## Consequences

`scripts/check-standards` gains a host LOC soft check with optional allowlist.
Host OpenAPI is split by domain (auth / admin CRUD / ops/*); CRUD documentation
must not be hand-duplicated beside Contribution harvest.

## Host adapter factories (Track A note)

Vault→driver construction for HotSwap (SMTP / SMS / S3 / AI vault snapshots)
lives in the Admin host under `apps/forge-admin/server/src/wiring/integration_drivers.rs`,
not inside `forge-module-integrations`. Reason: those builders depend on adapter
crates (`forge-messaging-smtp`, `forge-storage-s3`) that the integrations Module
must not Cargo-depend on. `IntegrationsRuntime` only apply/probe/HotSwap; the
Module owns vault + `IntegrationApply` seams. Further extract into adapter-side
factories is allowed later without changing this ADR.
