# AI-native foundation acceptance baseline

**Recorded commit:** `9619c834b59f61ccbc333874f313edafbca9ba2a` (`9619c83`)  
**Branch:** `feature/projections`  
**Admin schema SHA-256:** `D3BF11547542D515F1E31FC872C50E241C58BE2F5A077DC8E4EA71648C4AB88A`  
(`apps/forge-admin/web/src/spec/admin-schema.json`)  
**Recorded at:** 2026-12-05

## Scope

Evidence for Plans **4A** (projections), **4B** (worker), and **4C** Task 1
(observability/doctor). Does **not** claim Plan 3A model-gateway, Plan 3B
assistant/KB, or Plan 5 durable runs.

## Command evidence (exit 0 unless noted)

| Surface | Command / suite | Result |
|---------|-----------------|--------|
| Admin projection | `cargo test -p forge-admin-runtime --test projection` | pass |
| Agent capability tools | `cargo test -p forge-agent --test capability_tools` | pass |
| CRM/Orders | `cargo test -p forge-module-crm -p forge-module-orders` | pass |
| Worker lifecycle | `cargo test -p forge-module-worker --test worker_runtime` | pass |
| Worker role / no HTTP | `cargo test -p forge-admin-server --test worker_role` | pass |
| Smoke worker profile | `powershell -File scripts/smoke-examples.ps1` | pass |
| Trace contract | `cargo test -p forge-obs --test trace_contract` | pass |
| Metrics contract | `cargo test -p forge-web --test metrics_contract` | pass |
| Doctor codes | `cargo test -p forge-cli --test doctor` | pass |
| Dep edges | `powershell -File scripts/check-dep-edges.ps1` | pass |
| Multi-instance | `powershell -File scripts/check-multi-instance.ps1` | pass |
| Security audit | `powershell -File scripts/security-audit.ps1` | **fail** — RustSec advisory DB unreachable (network); licenses ok |
| Full workspace `--all-features` | deferred | Windows `windows` crate OOM / abort under all-features |
| `scripts/ci.sh` full gate | deferred | same cost + network advisory limitation |

## Capability surfaces covered

| Item | Evidence |
|------|----------|
| Simple CRUD | CRM/Orders module tests; legacy `AdminResourceContribution` collision test |
| No-CRUD command | Admin projection `non_crud_capability_composes_without_admin_projection` |
| Admin projection | `project_admin` + host `merge_admin_projections` |
| Agent tool | `capability_tools` / `invoke_capability_tool` deny-before-handler |
| Worker role | `--role worker` no listener; missing `FORGE_DATABASE_URL` fails closed |
| Capability catalog | compose catalog + Plan 1/2 on master lineage |
| Module strip / seams | Plan 2 Task gates already on `master` (`217bf08`) |
| Observability | deny-before-execute has no handler span; dual counters registered once |
| Doctor | frozen codes `CONTRACT_VERSION` / `FEATURE_MISSING` / `STARTUP_DI` / `RUNTIME_DOWN` |
| MCP read tools | Plan 3B Tasks 6–7 already marked done in program index (not re-run here) |
| Event consumer | outbox/role runtime present; not re-scored in this baseline |

## Score (dimensions only; no CRUD feature count)

| Dimension | Score | Notes |
|-----------|-------|-------|
| Composability | **pass** | Module/Bundle/Profile; worker profile separate from Admin |
| Contract stability | **pass** | Capability catalog + frozen doctor/metric names |
| Isolation | **pass** | dep-edges OK; Agent/Admin projections reference bindings |
| Security | **partial** | multi-instance + session suites OK; advisory DB network fail |
| Diagnostics | **pass** | doctor codes + capability deny event |
| AI authoring loop | **n/a** | Plan 3B assistant not in this commit |
| Projection consistency | **pass** | Admin + Agent adapters from same catalog objects |
| Ecosystem readiness | **partial** | mall/distribution modules exist; standards script still flags unexpected crates / mall `menu_seeds` |

## Limitations

1. Network-only RustSec advisory fetch failed; do not treat security as fully
   scored until `security-audit.ps1` succeeds online or with a pre-fetched DB.
2. Full `cargo test --workspace --all-features` and the Task 2 gate list were
   **not** re-run on this Windows host (resource / prior OOM). Targeted suites
   above are the recorded evidence.
3. Live-model / Plan 3A gateway runs are out of scope (WIP left alone).

## Verdict

**Conditional accept** for Plans 4A–4C Task 1 on commit `9619c83`: projection and
worker adapters are evidenced; observability/doctor contracts are green;
security advisories and full workspace all-features remain open gates.
