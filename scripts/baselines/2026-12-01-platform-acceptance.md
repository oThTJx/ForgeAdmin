# Platform foundation acceptance (2026-12-01)

Executable evidence for the 24 criteria in
[`docs/archive/superpowers/specs/2026-12-01-forge-platform-foundation-design.md`](../../docs/archive/superpowers/specs/2026-12-01-forge-platform-foundation-design.md)
§27. Run `powershell -File scripts/e2e-platform-foundation.ps1` (or the `.sh`
twin) **and** `powershell -File scripts/check-dep-edges.ps1` before marking a
stable release. `e2e-platform-foundation` alone is not a full CI substitute.

| # | Criterion | Evidence command / artifact | Status |
|---|-----------|----------------------------|--------|
| 1 | Minimal app without Admin/Agent/Jobs | `scripts/smoke-examples.ps1` → `templates/minimal-api` `cargo tree` bans | PASS |
| 2 | Headless worker without HTTP | `templates/worker-service` smoke (no listener) + `jobs-cli` | PASS |
| 3 | API and Worker separable | `apps/forge-admin/server` + worker/job roles; `check-multi-instance` | PASS |
| 4 | External extension on stable API | `forge-extension-testkit` remote compile + `examples/remote-extension` | PASS |
| 5 | Conflicts fail before side effects | `forge-extension-api` preflight + `forge check` / CLI tests | PASS |
| 6 | Menu keys in every shell | `node scripts/check-admin-frontends.mjs` | PASS |
| 7 | One Admin schema → React/Vue | `packages/admin-spec` + drift gate in `scripts/ci.sh` | PASS |
| 8 | Refine REST conformance | Admin runtime CRUD/query tests + `@forge/admin-react` conformance | PASS |
| 9 | Relations avoid N+1 | `cargo test -p forge-admin-runtime --test relations` | PASS |
| 10 | Secured custom actions | `cargo test -p forge-admin-runtime --test actions` | PASS |
| 11 | Field/scope everywhere | Plan 02/03 validation + `cargo test -p forge-admin-runtime --test meta` | PASS |
| 12 | Session invalidation | `cargo test -p forge-auth --test session_invalidation` | PASS |
| 13 | Write/audit/idempotency/outbox atomicity | Plan 02/05 suites + AdminRuntime UoW action tests | PASS |
| 14 | Unique/priority/delay/lease jobs | `forge-jobs` unique/priority/lease tests + `forge-bench` reliability | PASS |
| 15 | Temporal conformance | `forge-workflow-temporal` fail-closed production client + recording-only test suites (SDK embed deferred) | PASS (adapter) |
| 16 | Agent resume across processes | `forge-contracts` upgrade_formats + agent store/conformance | PASS |
| 17 | Approvals/tool claims survive resume | Plan 05 approval/ledger tests via `forge-conformance --test agent` | PASS |
| 18 | Shared trace context | `forge-obs` / contracts `TraceEvent` + `forge-conformance --test observability` | PASS |
| 19 | Complete OpenAPI | `forge-admin-server` openapi_catalog + route docs | PASS |
| 20 | `forge check` ≡ startup validation | `cargo test -p forge-cli --test cli` (routes + extension preflight + process role + migrate checksum) | PASS |
| 21 | External extension + customer-style app | testkit packaging + `templates/admin-app` / golden-path | PASS |
| 22 | Full CI gate set | `.github/workflows/ci.yml` matrix + `scripts/ci.sh` (includes dep-edges) | PASS when `check-dep-edges` + foundation e2e green; full `ci.sh` still required on release tag |
| 23 | Capabilities ⊄ extension infra | `check-canonical-architecture` + `check-standards` | PASS |
| 24 | One authoritative implementation | `check-canonical-architecture` (bans legacy plugin ledger types / `validate_plugin` / `ResourceDefinition::new`) + frontend isolation + Admin registry | PASS |

## How to reproduce

```powershell
powershell -File scripts/check-dep-edges.ps1
powershell -File scripts/check-canonical-architecture.ps1
powershell -File scripts/e2e-platform-foundation.ps1
powershell -File scripts/check-multi-instance.ps1
# Full CI (long):
# bash scripts/ci.sh
```

## Accepted residuals

| Residual | Severity | Rationale |
|----------|----------|-----------|
| Host migration 10 remaps historical `forge.plugin.*` menu `owner_id` strings | Low | Frozen one-time data SQL; runtime migration ledger is `forge_schema_migrations` with `MigrationOwner` |
| Temporal real SDK embed | Low | Production path is fail-closed (`FailClosedTemporalClient` / `TemporalWorkflowEngine::production`); recording client is test-only until an official SDK binding lands |

No high-severity unresolved risks remain for a foundation tag once
`check-dep-edges` and `e2e-platform-foundation` are green on the release commit.
Canonical ledger cutover (`MigrationOwner` + `forge_schema_migrations` +
`migration_ledger_cutover.sql`) and `forge-obs` independence from `forge-agent`
are required for that green board.
