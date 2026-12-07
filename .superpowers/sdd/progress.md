# Scorecard gap closure (C → B → A) SDD Progress

Branch: feat/scorecard-cba-2026-12-07
Worktree: .worktrees/docs-dx-hardening
Base: master @ a182afc
Commits: none yet

## Tracks
- C / B / A implementation: complete (optional commits open; enterprise_auth extract deferred)
- Tenant PG IT: PASS
- Final hygiene review: applied

## Final hygiene (2026-12-07)
- Deleted `openapi_catalog` compatibility shim; callers → `openapi/`
- `check-admin-frontends` scans `openapi/*.rs` shards
- `LoginMfaDeps` / `SharedLoginMfa` only via `forge-module-system-api` (no system crate dual export)
- Removed dead `map_api`, unused imports, stale login comment
- Deduped WebAuthn assert peek/load helpers in `mfa.rs`
- Docs-claims fixtures: ephemeral `.run/` only (gitignore); no durable overclaim junk
- OPENAPI-CLIENTS.md points at shards
