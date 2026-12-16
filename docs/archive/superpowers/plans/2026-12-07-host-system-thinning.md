> **Historical.** Completed plan/spec. Paths and commands may be stale; current code and live docs win. Authority: `docs/STANDARDS.md`.

﻿# Host / System Thinning Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Split OpenAPI into domain shards with Contribution-harvested Admin CRUD, introduce `forge-module-system-api` consumed by the host, collapse audience/recipients into messaging, slim fat wiring, and add ADR-024 host budget gates — without splitting the system module crate.

**Architecture:** Host orchestrates Module registration and binds; DTOs flow through `-api`; OpenAPI CRUD is derived; auth/ops OpenAPI remain hand shards; enterprise_auth extraction is the last phase and **requires Track B merged**.

**Tech Stack:** Rust workspace, `modules.toml`, `check-modules` / `check-dep-edges` / `check-standards`, existing OpenAPI unit tests.

**Spec:** `docs/superpowers/specs/2026-12-07-host-system-thinning-design.md`

## Global Constraints

- Vocabulary: Module / Bundle / Profile / Seam / Contribution; ADR-023 for `-api`.
- Do **not** split `forge-module-system` into multiple modules.
- Do **not** change WebAuthn login semantics.
- Do **not** start Task 6 (enterprise_auth move) until Track B is merged.
- Do not commit unless the user explicitly asks.
- Verify structural gates: `node scripts/check-modules.mjs`, `powershell -File scripts/check-dep-edges.ps1`, `powershell -File scripts/check-standards.ps1`.

## File map

| Path | Role |
|------|------|
| `apps/forge-admin/server/src/openapi/` | New shard module |
| `apps/forge-admin/server/src/openapi_catalog.rs` | **Deleted** after move to `openapi/` shards |
| `crates/modules/forge-module-system-api/` | New contract crate |
| `crates/modules/forge-module-system/` | Depend on `-api`; re-export or use shared DTOs |
| `modules.toml` | `api = "forge-module-system-api"` |
| `apps/forge-admin/server/src/wiring/audience.rs` | **Keep** host `CatalogAudienceResolver` (system CatalogStore); do not move into messaging |
| `apps/forge-admin/server/src/wiring/recipients.rs` | Move into messaging (+api if needed) |
| `crates/modules/forge-module-messaging(-api)/` | Own recipients; keep `AudienceResolver` trait only |
| `apps/forge-admin/server/src/wiring/integrations_runtime.rs` | Slim; drivers in module/adapter |
| `docs/ADR/024-host-thinness-budget.md` | New ADR |
| `docs/STANDARDS.md` | Pointer + budgets |
| `scripts/check-standards.*` | LOC soft gate fixture |

---

### Task 1: ADR-024 + STANDARDS pointer

**Files:**
- Create: `docs/ADR/024-host-thinness-budget.md`
- Modify: `docs/STANDARDS.md` (HTTP/host section)

- [x] **Step 1: Write ADR-024**

```markdown
# ADR-024: Host thinness budget

**Status:** Accepted
**Date:** 2026-12-07
**Depends on:** ADR-021, ADR-023

## Decision

Profile hosts under `apps/*/server` orchestrate composition. Soft budgets:

- `src/wiring/*.rs`: prefer ≤ 400 lines; exceptions require allowlist + reason.
- OpenAPI lives under `src/openapi/*.rs` shards; prefer ≤ 800 lines per shard.
- Admin CRUD OpenAPI paths are harvested from `AdminResourceContribution` only.

## Consequences

`scripts/check-standards` gains a host LOC soft check with allowlist.
```

- [x] **Step 2: Link from STANDARDS** §6 or host assembly bullet.

- [ ] **Step 3: Commit (optional)**

```bash
git add docs/ADR/024-host-thinness-budget.md docs/STANDARDS.md
git commit -m "$(cat <<'EOF'
docs: accept ADR-024 host thinness budget

EOF
)"
```

---

### Task 2: OpenAPI domain split (no behavior change)

**Files:**
- Create: `apps/forge-admin/server/src/openapi/mod.rs`
- Create: `apps/forge-admin/server/src/openapi/auth.rs`
- Create: `apps/forge-admin/server/src/openapi/admin_crud.rs` (initially move existing CRUD blocks)
- Create: `apps/forge-admin/server/src/openapi/ops.rs` (jobs/ai/messaging/misc)
- Create: `apps/forge-admin/server/src/openapi/common.rs`
- Modify: `apps/forge-admin/server/src/lib.rs` / `main` / callers of `openapi_catalog`
- Delete or shrink: `openapi_catalog.rs`

- [x] **Step 1: Capture baseline**

```powershell
cargo test -p forge-admin-server openapi -- --nocapture
```

Record passing test names.

- [x] **Step 2: Move code mechanically into shards**; `mod.rs` exposes the same `build_openapi` (or current public fn name) signature.

- [x] **Step 3: Re-run baseline tests — expect PASS** (pure move).

- [x] **Step 4: Grep gate**

```powershell
rg "openapi_catalog" apps/forge-admin/server/src --glob "*.rs"
```

Expected: only re-export or zero hits.

- [ ] **Step 5: Commit (optional)**

```bash
git commit -m "$(cat <<'EOF'
refactor(server): split openapi_catalog into domain shards

EOF
)"
```

---

### Task 3: Extend existing Admin CRUD OpenAPI harvest (no second helper)

**Files:**
- Modify: `apps/forge-admin/server/src/openapi/admin_crud.rs` (after Task 2 split; today logic lives in `openapi_catalog.rs`)
- Keep using: `collect_host_admin_resources`, `document_resource_crud`, `document_admin_specs_crud`
- Test: extend existing OpenAPI unit tests in that module

- [x] **Step 1: Inventory duplicates**

```powershell
rg "document_resource_crud|/admin/" apps/forge-admin/server/src/openapi_catalog.rs
```

List hand-authored `/admin/*` CRUD paths that already go through `document_resource_crud` via `collect_host_admin_resources`.

- [x] **Step 2: Failing test**

```rust
#[test]
fn openapi_has_no_hand_duplicate_for_harvested_resource_list_paths() {
    // for each spec in collect_host_admin_resources()
    // assert exactly one list path documentation entry
}
```

- [x] **Step 3: Delete hand-duplicated CRUD path blocks**; route all Admin resource CRUD solely through existing `document_admin_specs_crud` / `document_resource_crud`. Do **not** invent a parallel harvest API.

- [x] **Step 4: Keep auth/MFA/ops hand-authored** — `/auth/login` still documented.

- [x] **Step 5: `cargo test -p forge-admin-server` OpenAPI-related + `export-admin-schema` smoke if present.

- [ ] **Step 6: Commit (optional)**

```bash
git commit -m "$(cat <<'EOF'
refactor(server): drop hand-duplicated Admin CRUD OpenAPI paths

EOF
)"
```

---

### Task 4: Create `forge-module-system-api` + host DTO consumer

**Files:**
- Create: `crates/modules/forge-module-system-api/Cargo.toml`
- Create: `crates/modules/forge-module-system-api/src/lib.rs`
- Modify: root `Cargo.toml` workspace members + dep
- Modify: `crates/modules/forge-module-system/Cargo.toml` — depend on `-api`
- Modify: `modules.toml` — `api = "forge-module-system-api"`
- Modify: host `Cargo.toml` + wiring imports for MFA/session DTOs
- Modify: `scripts/check-modules.fixtures` if inventory fixtures need the new crate

- [x] **Step 1: Scaffold crate**

```toml
[package]
name = "forge-module-system-api"
version = "0.1.0"
edition = "2021"

[dependencies]
serde = { version = "1", features = ["derive"] }
# add only what DTOs need — no sqlx
```

Move **pure** DTO/types used across host wiring (start with types referenced by `LoginMfaDeps` public shapes / pending ticket view if they are `pub` and IO-free). Keep traits IO-free per ADR-023.

- [x] **Step 2: Failing dep-edge / modules check if api field empty** — after setting `modules.toml`, run:

```powershell
node scripts/check-modules.mjs
powershell -File scripts/check-dep-edges.ps1
```

Expected: FAIL until crate wired; then PASS.

- [x] **Step 3: Host import grep gate**

After migration, wiring files must not import moved DTOs from `forge_module_system::…`:

```powershell
rg "use forge_module_system::.*(MfaPending|LoginMfa)" apps/forge-admin/server/src/wiring
```

Expected: no matches (adjust pattern to the exact moved names).

- [x] **Step 4: `cargo check -p forge-admin-server` PASS**

- [ ] **Step 5: Commit (optional)**

```bash
git commit -m "$(cat <<'EOF'
feat: add forge-module-system-api and host DTO consumption

EOF
)"
```

---

### Task 5: Move recipients into messaging; keep host audience; slim integrations/ai

**Files:**
- Modify: `crates/modules/forge-module-messaging` (+ `-api` if recipient types cross boundary)
- Modify: `apps/forge-admin/server/src/wiring/mod.rs`, `integrations_runtime.rs`, `ai.rs`
- Keep: `wiring/audience.rs` (`CatalogAudienceResolver` — system `CatalogStore` / `dept_scope`)
- Delete: `wiring/recipients.rs` after move into messaging

- [x] **Step 1: Move recipients** symbols into messaging; host only binds/installs.

- [x] **Step 2: Audience stays host** — still implements `forge_module_messaging_api::AudienceResolver`. **Forbidden:** messaging Cargo-depending on `forge-module-system`.

- [x] **Step 3: HotSwap slim** — driver construction moved to host `wiring/integration_drivers.rs` (adapter crates stay out of `forge-module-integrations`; see ADR-024 note). `integrations_runtime` apply/probe/HotSwap only; LOC 489→331.

Measurable gate after Step 3:

```powershell
# integrations_runtime.rs line count must drop vs pre-task baseline (record both in PR notes)
# and must not contain provider-specific connect/config blobs that belong in the module
rg "HotSwap|driver" apps/forge-admin/server/src/wiring/integrations_runtime.rs
```

- [x] **Step 4: Trim `ai.rs`** to bind/orchestrate only; feature modules own policy bodies.

Gate: `ai.rs` ≤ 400 lines **or** on ADR-024 allowlist with reason `pending further AI extract`.

- [x] **Step 5: Gates**

```powershell
cargo check -p forge-admin-server
powershell -File scripts/check-dep-edges.ps1
powershell -File scripts/check-standards.ps1
```

Expected: PASS (no messaging→system edge)

- [ ] **Step 6: Commit (optional)**

```bash
git commit -m "$(cat <<'EOF'
refactor(host): move recipients into messaging; slim integrations/ai wiring

EOF
)"
```

---

### Task 5b: MODULE-AUTHORING system-api example

**Files:**
- Modify: `docs/MODULE-AUTHORING.md`

- [x] **Step 1: Add short example** after `-api` / contract crate section:

```markdown
### Example: `forge-module-system-api`

Cross-boundary MFA/session DTOs live in `forge-module-system-api`.
The Admin host may depend on that crate for DI types while still linking
`forge-module-system` for `Module` registration. Other modules must not
import `forge-module-system` impl (ADR-023 / `check-dep-edges`).
```

- [ ] **Step 2: Commit (optional)** with Task 4 or alone.

---

### Task 6: Standards LOC soft gate (+ optional enterprise_auth extract)

**Files:**
- Modify: `scripts/check-standards.ps1` / `.sh`
- Add fixture under `scripts/` allowlist JSON/toml if needed
- **Only if Track B merged:** extract remaining MFA wiring duplication carefully — otherwise skip extraction and document deferral in ROADMAP

- [x] **Step 1: Implement soft check**

Pseudocode for standards script:

```powershell
# For each apps/forge-admin/server/src/wiring/*.rs
# if lines > 400 and path not in allowlist -> fail with message
# For each apps/forge-admin/server/src/openapi/*.rs
# if lines > 800 -> fail
```

Seed allowlist with current known offenders **with ticket comment**, then shrink allowlist as files slim.

- [x] **Step 2: Self-test fixture** — oversize dummy file in fixtures dir fails; normal pass.

- [x] **Step 3: If B merged**, enterprise_auth host extract — **deferred** (B complete in this WIP branch but not on master); ROADMAP thinning row documents Partial + deferral.

- [x] **Step 4: Update `docs/ROADMAP.md` thinning row to done/partial with evidence links.

- [ ] **Step 5: Commit (optional)**

```bash
git commit -m "$(cat <<'EOF'
chore: enforce host wiring/openapi soft LOC budgets

EOF
)"
```

---

## Spec coverage

| Spec ID | Task |
|---------|------|
| A1–A2 | Tasks 2–3 |
| A3–A4 | Task 4 |
| A5 | Task 5 (recipients + host audience) |
| A6 | Tasks 1 + 6 |
| A7 | Global Constraints |
| Doc §8 MODULE-AUTHORING | Task 5b |

## Execution handoff

Implementation order vs other tracks: **C → B → A**. Within A: Tasks 1–5 can proceed after C; Task 6 enterprise_auth extract waits on B.
