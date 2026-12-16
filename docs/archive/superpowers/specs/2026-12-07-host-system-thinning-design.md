> **Historical.** Completed plan/spec. Paths and commands may be stale; current code and live docs win. Authority: `docs/STANDARDS.md`.

# Spec: Host / System thinning + `*-api` adoption

**Status:** Accepted design (2026-12-07; post-review fixes)  
**Track:** A — Architecture & modularity  
**Owner:** Platform (host + modules)  
**Depends on:** ADR-021, ADR-022, ADR-023; Track B must land before enterprise_auth wiring extraction  
**Implements-after:** **C → B → A** program order (see `docs/superpowers/README.md`); **Track B required before enterprise_auth wiring extraction**  
**Inputs:** Project scorecard gap (host/`system` thick, sparse `*-api`); wiring LOC inventory; ADR-023

## 1. Objective

Make the Admin Profile host **orchestrate**, not accumulate product logic; make `forge-module-system` expose a real `-api` surface with at least one forced consumer edge; keep Contribution/Seam fail-closed invariants.

Measurable outcomes:

1. `openapi_catalog.rs` monolith split into domain shards; Admin CRUD OpenAPI harvested only from `AdminResourceContribution` (extend existing `collect_host_admin_resources` / `document_resource_crud`; delete hand duplicates).
2. `forge-module-system-api` exists, listed in `modules.toml`, and host DI/wiring imports MFA/session DTOs from `-api` only.
3. **`recipients`** (and pure messaging types) move into messaging(+api). **`CatalogAudienceResolver` stays host-owned** (it needs `CatalogStore` / `dept_scope` from system — messaging must not depend on system impl per ADR-023 / `check-dep-edges`). Optionally extract `AudienceResolver` binding helpers only.
4. HotSwap driver bodies leave `integrations_runtime.rs`; ADR-024 + standards LOC gate.

## 2. Decisions

| # | Question | Choice |
|---|----------|--------|
| Q1 | Split `system` into multiple modules? | **No** this track — too high risk; thin seams instead |
| Q2 | OpenAPI strategy | **Domain shards** + **CRUD-only Contribution harvest**; auth/ops stay hand-authored single-source shards |
| Q3 | First `-api` consumer | **Host** consumes system DTOs via `-api`; second proof = messaging owns **recipients** (+api types); audience resolver stays host adapter |
| Q4 | Capability forced migration? | **No** — ADR-022 compatibility window remains |
| Q5 | enterprise_auth host extraction | **After Track B** WebAuthn assert routes land |
| Q6 | LOC gate | Soft cap on `wiring/*.rs` with allowlist; `openapi_*.rs` counted separately |

## 3. Non-goals

- Splitting `forge-module-system` into multiple Module crates.
- Forcing every module to grow a `-api` crate in one pass (only system + messaging proof edges).
- Changing WebAuthn / MFA login semantics (Track B).
- Full Capability-only invokable surface.
- Rewriting frontend `registry.tsx` modularity (FE coupling acknowledged; out of scope).

## 4. Current state (evidence)

- Host wiring: `apps/forge-admin/server/src/wiring/` (~21 files, ~3k LOC); fat files include `integrations_runtime.rs`, `ai.rs`, `modules.rs`, `enterprise_auth.rs`.
- OpenAPI: `apps/forge-admin/server/src/openapi_catalog.rs` (~2.5k LOC) hand-maintains ops + resources.
- System: `crates/modules/forge-module-system` (~6.8k LOC); `modules.toml` `api = ""`.
- Existing `-api`: `forge-module-messaging-api`, `forge-module-distribution-api` only.
- No other product module Cargo-depends on `forge-module-system` today (only host + fixtures).

## 5. Target architecture

```mermaid
flowchart TB
  subgraph host [forge-admin-server]
    Wiring[wiring orchestration]
    OpenApiAuth[openapi/auth.rs]
    OpenApiCrud[openapi/admin_crud.rs harvest]
    OpenApiOps[openapi/jobs_ai_ops.rs]
  end
  subgraph modules [modules]
    SystemApi[forge-module-system-api]
    SystemImpl[forge-module-system]
    MsgApi[forge-module-messaging-api]
    MsgImpl[forge-module-messaging]
  end
  Wiring -->|DTO types| SystemApi
  Wiring -->|Module register| SystemImpl
  OpenApiCrud -->|AdminResourceContribution| SystemImpl
  OpenApiCrud -->|AdminResourceContribution| MsgImpl
  Wiring --> MsgApi
  MsgImpl --> MsgApi
  SystemImpl --> SystemApi
```

### 5.1 OpenAPI shards

Suggested layout under `apps/forge-admin/server/src/openapi/`:

| File | Owns |
|------|------|
| `mod.rs` | `build_openapi()` compose |
| `auth.rs` | login/MFA/session paths (hand-authored) |
| `admin_crud.rs` | list/get/create/patch/… from Contribution specs |
| `jobs.rs` / `ai.rs` / `messaging_ops.rs` | non-CRUD ops (hand-authored) |
| `common.rs` | shared schema helpers / error envelope |

Rule: if a path is Admin resource CRUD derived from `AdminResourceSpec`, it **must not** be duplicated as a hand path in another shard.

### 5.2 `forge-module-system-api`

Minimum public surface (names illustrative; plan locks exact items):

- MFA / pending ticket view DTOs used by host DI signatures where types currently leak from system.
- Public user / session summary types if host OpenAPI or wiring references them.
- Pure hooks only (ADR-023); no DB I/O in `-api`.

Host `Cargo.toml`: depend on both `forge-module-system` (Module) and `forge-module-system-api` (DTOs). Wiring files that today `use forge_module_system::…` for DTOs switch to `forge_module_system_api::…`.

### 5.3 Recipients vs audience (dep-edge safe)

| Piece | Today | Target |
|-------|-------|--------|
| `wiring/recipients.rs` | Host | Move into `forge-module-messaging` (+ `-api` types if needed) |
| `wiring/audience.rs` (`CatalogAudienceResolver`) | Host; uses `forge_module_system::{CatalogStore, dept_scope}` | **Remain host** (or move into `forge-module-system` as a Contribution-installed adapter). Must **not** land in messaging — that would create messaging→system impl edge |

Host still only binds `AudienceResolver` / recipient helpers at composition time.

### 5.4 ADR-024 — Host thinness budget

Accept a short ADR:

- `wiring/*.rs` soft max lines (recommend **400**); exceptions listed in `scripts/check-standards` allowlist with reason.
- OpenAPI shards: prefer **under 800** lines; monolith `openapi_catalog.rs` deleted after split.
- Enforcement: PowerShell/Bash twin or extension of `check-canonical-architecture` / `check-standards`.

## 6. Acceptance

| ID | Criterion |
|----|-----------|
| A1 | `openapi_catalog.rs` removed or thin re-export; shards compile; OpenAPI smoke/unit tests green |
| A2 | Admin CRUD paths in OpenAPI match Contribution resource ids (drift test or existing export gate extended) |
| A3 | `forge-module-system-api` in workspace + `modules.toml`; `check-modules.mjs` / `check-dep-edges` pass |
| A4 | Host wiring DTO imports for MFA/session come from `-api` (grep gate in plan) |
| A5 | `wiring/recipients.rs` deleted/moved into messaging; `audience.rs` remains host (or system) adapter implementing messaging-api `AudienceResolver`; `check-dep-edges` still green |
| A6 | ADR-024 + STANDARDS pointer + standards fixture covering oversize wiring file |
| A7 | No WebAuthn login behavior change in this track’s commits |

## 7. Risks

| Risk | Mitigation |
|------|------------|
| OpenAPI split breaks catalog tests | Keep `build_openapi` signature; move tests with shards |
| Premature enterprise_auth move conflicts with Track B | Phase-gate in plan: after B |
| `-api` becomes dumping ground | Only DTOs/hooks with ≥1 consumer |
| LOC gate noise | Allowlist + separate openapi metering |

## 8. Doc impact

- New: `docs/ADR/024-host-thinness-budget.md`
- Update: `docs/STANDARDS.md` (host wiring / openapi shard rules), `docs/MODULE-AUTHORING.md` (system-api example), `docs/ROADMAP.md` (thinning done when A lands)
- `docs/superpowers/README.md` lists this track

## 9. Relationship to prior work

- Extends ADR-023; does not replace ADR-021/022.
- Aligns with platform-completeness “OpenAPI from Contribution for Admin resources” without claiming full OpenAPI codegen.
