# ADR-023: Module `-api` surface freeze

**Status:** Accepted  
**Date:** 2026-12-05  
**Depends on:** ADR-021, ADR-022

## Decision

Cross-module compile-time dependencies go through `forge-module-<name>-api` only.
Implementation crates (`forge-module-<name>`) are never imported by other modules.
`contract_version` in `modules.toml` equals the `-api` crate semver.

Pure hooks remain IO-free (no DB/clock/ambient state); escape hatches are event
consumers or declared Module dependencies. See `docs/MODULE-AUTHORING.md`.

## Consequences

- `scripts/check-dep-edges.ps1 -Fixture bad-module-dep` rejects impl→impl edges.
- Capability / Metric / Event DTO ownership lives on the `-api` (or contracts)
  surface; providers bind handlers via Contribution.
