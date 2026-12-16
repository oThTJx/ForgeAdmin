# Module Kind Directory Layout Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Move every Forge module under `crates/modules/<kind>/forge-module-*`, keep Cargo package names / Module ids unchanged, and enforce path↔`module_kind` with a fail-closed Node CI check (L1–L6).

**Architecture:** Disk layout mirrors ADR-030 `ModuleKind`. Authority stays on `ModuleDescriptor` → `export-module-catalog` + `modules.toml` crate/api names. `scripts/check-module-layout.mjs` compares catalog, toml, workspace members, and the tree. No kind field in `modules.toml`; no package renames.

**Tech Stack:** Node gates (layout/modules/migrations), Cargo workspace paths, PowerShell/bash standards wrappers, `export-module-catalog`.

**Spec:** [`docs/superpowers/specs/2026-12-16-module-kind-directory-layout-design.md`](../specs/2026-12-16-module-kind-directory-layout-design.md) (review amendments §0 applied)

## Global Constraints

- Vocabulary remains Module / Bundle / Profile / Seam / Contribution.
- Path: `crates/modules/<kind>/forge-module-<name>/`; `<kind> ∈ {platform,app,hosted,internal}`.
- Cargo package name = leaf directory = `forge-module-<name>`; id = `forge.module.<name>`.
- `-api` co-located with impl; no `forge-app-*` / `forge-hosted-*` renames.
- Do not change any module's `module_kind` assignment.
- Do not rewrite historical plans/specs or dated security reviews.
- Every commit that touches the workspace tree must leave `cargo metadata` buildable.
- Do not commit unless the human partner explicitly authorizes commits.
- Prefer `git mv`. Layout gate is **Node** (`check-module-layout.mjs`), not PowerShell.

## File map

| File | Role |
|------|------|
| `scripts/check-module-layout.mjs` | L1–L6 layout gate |
| `scripts/check-module-layout.fixtures/**` | SelfTest trees |
| `crates/modules/{platform,app,hosted,internal}/**` | Moved crates |
| `Cargo.toml` | members + workspace.dependency paths |
| `scripts/migrations.lock.json` | Refresh keys only after move |
| `scripts/check-modules.mjs` | Member path resolve `crates/modules/*/${crate}` |
| `scripts/check-canonical-architecture.(ps1\|sh)` | Fail-closed manifest resolve |
| `scripts/check-standards.(ps1\|sh)` | Call layout.mjs; drop `$allowed` §10 |
| `scripts/check-admin-frontends.mjs` / `check-strip-matrix.ps1` / `ai-gates.yml` | Nested paths |
| `scripts/check-ai-cutover.mjs` / `check-agent-runtime-boundaries.mjs` | Nested scan roots; missing root = fail |
| `scripts/check-modules.fixtures/**` | Fixture member paths |
| Normative docs + `docs/MIGRATIONS.md` + ai-authoring guides | Path copy |

## Kind map (frozen)

| Kind | Crates |
|------|--------|
| `platform` | system(+api), settings, task, storage, messaging(+api), integrations(+api), payment(+api), ai(+api), assistant, member |
| `app` | mall(+api), cms, crm |
| `hosted` | distribution(+api) |
| `internal` | health, worker, case-analysis |

---

### Task 1: `check-module-layout.mjs` + fixtures (TDD)

**Files:**
- Create: `scripts/check-module-layout.mjs`
- Create: `scripts/check-module-layout.fixtures/{valid,flat-root,kind-mismatch,orphan-api,bad-prefix,unknown-crate}/**`

**Interfaces:**
- Consumes: fixture JSON (`catalog.json`, `modules-toml-crates.json`, `members.json`) + fixture tree under `crates/modules/`
- Produces: `node scripts/check-module-layout.mjs --self-test` exit 0; CLI also supports live mode (implemented in Task 3 after migrate, or stubbed to require `--self-test` until then)

- [ ] **Step 1: Scaffold fixture `valid/`**

```text
scripts/check-module-layout.fixtures/valid/
  catalog.json
  modules-toml-crates.json
  members.json
  crates/modules/README.md
  crates/modules/platform/forge-module-system/Cargo.toml
  crates/modules/app/forge-module-mall/Cargo.toml
  crates/modules/hosted/forge-module-distribution/Cargo.toml
  crates/modules/hosted/forge-module-distribution-api/Cargo.toml
  crates/modules/internal/forge-module-health/Cargo.toml
```

Each `Cargo.toml`:

```toml
[package]
name = "forge-module-system"
version = "0.0.0"
edition = "2021"
```

(`name` matches directory.)

`catalog.json`:

```json
[
  {"id":"forge.module.system","module_kind":"platform","hosts":[]},
  {"id":"forge.module.mall","module_kind":"app","hosts":[]},
  {"id":"forge.module.distribution","module_kind":"hosted","hosts":["forge.module.mall"]},
  {"id":"forge.module.health","module_kind":"internal","hosts":[]}
]
```

`modules-toml-crates.json`:

```json
{
  "forge.module.system": {"crate":"forge-module-system","api":""},
  "forge.module.mall": {"crate":"forge-module-mall","api":""},
  "forge.module.distribution": {"crate":"forge-module-distribution","api":"forge-module-distribution-api"},
  "forge.module.health": {"crate":"forge-module-health","api":""}
}
```

`members.json` (workspace member path strings):

```json
[
  "crates/modules/platform/forge-module-system",
  "crates/modules/app/forge-module-mall",
  "crates/modules/hosted/forge-module-distribution",
  "crates/modules/hosted/forge-module-distribution-api",
  "crates/modules/internal/forge-module-health"
]
```

- [ ] **Step 2: Negative fixtures**

| Fixture | Setup | Expect code |
|---------|--------|-------------|
| `flat-root` | valid + `crates/modules/forge-module-extra/` | `L1` |
| `kind-mismatch` | system under `app/` but catalog `platform`; members path wrong | `L2` |
| `orphan-api` | only `hosted/forge-module-distribution-api/` | `L3` |
| `bad-prefix` | `app/forge-app-mall/` name `forge-app-mall` | `L5` |
| `unknown-crate` | valid + `platform/forge-module-foo/` (not in catalog/toml) | `L6` |

Each needs the three JSON files adjusted so only the intended rule fails (or assert expected code is present).

- [ ] **Step 3: Write failing CLI stub**

`scripts/check-module-layout.mjs`:

```javascript
#!/usr/bin/env node
/**
 * L1–L6 module layout gate.
 * Spec: docs/superpowers/specs/2026-12-16-module-kind-directory-layout-design.md
 *
 *   node scripts/check-module-layout.mjs --self-test
 *   node scripts/check-module-layout.mjs
 */
import { existsSync } from "node:fs";

const ALLOWED_KINDS = new Set(["platform", "app", "hosted", "internal"]);

function fail(msg) {
  console.error(`FAIL: ${msg}`);
  process.exit(1);
}

if (process.argv.includes("--self-test")) {
  fail("self-test not implemented");
}
fail("live mode not implemented");
```

- [ ] **Step 4: Run — expect fail**

Run: `node scripts/check-module-layout.mjs --self-test`

Expected: exit 1, `self-test not implemented`.

- [ ] **Step 5: Implement `checkLayout({ modulesRoot, catalog, tomlCrates, members })`**

Return `string[]` of `"L#: message"`. Core rules:

```javascript
function checkLayout({ modulesRoot, catalog, tomlCrates, members }) {
  const violations = [];
  const memberSet = new Set(members.map((m) => m.replaceAll("\\", "/")));

  // L1: root entries — only README.md files + allowed kind dirs (subset OK)
  // ... readdir modulesRoot ...
  // if dir and !ALLOWED_KINDS.has(name) → L1
  // if file and name !== "README.md" → L1
  // do NOT require all four kinds to exist

  // Index disk crates under existing kind dirs; L4/L5 on names + package.name

  // L2: for each catalog row, resolve crate via tomlCrates[id].crate;
  //     expected member = `crates/modules/${kind}/${crate}`;
  //     must be in memberSet and exist on disk

  // L3: each *-api dir has sibling impl

  // L6: every disk forge-module-* impl (not *-api) must be a toml/catalog crate;
  //     every *-api dir name must equal some toml api field

  return violations;
}
```

Wire `--self-test` to run each fixture dir: load JSON, call `checkLayout`, assert pass/fail + code.

- [ ] **Step 6: Run SelfTest — expect pass**

Run: `node scripts/check-module-layout.mjs --self-test`

Expected: prints OK per fixture; exit 0.

- [ ] **Step 7: Commit (only if human authorized)**

```bash
git add scripts/check-module-layout.mjs scripts/check-module-layout.fixtures
git commit -m "$(cat <<'EOF'
test: add Node module kind layout gate (L1–L6)

EOF
)"
```

---

### Task 2: Move crates + fix workspace paths (one buildable commit)

**Files:**
- Create kind dirs; `git mv` all modules per Kind map
- Modify: root `Cargo.toml` members / default-members / `[workspace.dependencies]` paths
- Grep-fix any remaining `path = "crates/modules/forge-module-..."` under `crates/` / `apps/` / `examples/`

**Interfaces:**
- Produces: nested tree + `cargo metadata -q --format-version 1 --no-deps` exit 0

- [ ] **Step 1: Create kind dirs and `git mv`**

```powershell
New-Item -ItemType Directory -Force -Path `
  crates/modules/platform, crates/modules/app, crates/modules/hosted, crates/modules/internal | Out-Null

$platform = @(
  "forge-module-system","forge-module-system-api",
  "forge-module-settings","forge-module-task","forge-module-storage",
  "forge-module-messaging","forge-module-messaging-api",
  "forge-module-integrations","forge-module-integrations-api",
  "forge-module-payment","forge-module-payment-api",
  "forge-module-ai","forge-module-ai-api",
  "forge-module-assistant","forge-module-member"
)
foreach ($c in $platform) { git mv "crates/modules/$c" "crates/modules/platform/$c" }

foreach ($c in @("forge-module-mall","forge-module-mall-api","forge-module-cms","forge-module-crm")) {
  git mv "crates/modules/$c" "crates/modules/app/$c"
}
foreach ($c in @("forge-module-distribution","forge-module-distribution-api")) {
  git mv "crates/modules/$c" "crates/modules/hosted/$c"
}
foreach ($c in @("forge-module-health","forge-module-worker","forge-module-case-analysis")) {
  git mv "crates/modules/$c" "crates/modules/internal/$c"
}
```

- [ ] **Step 2: Rewrite every modules path in root `Cargo.toml`**

| Old prefix | New prefix |
|------------|------------|
| `crates/modules/forge-module-system` (+ `-api`) | `crates/modules/platform/...` |
| settings/task/storage/messaging(+api)/integrations(+api)/payment(+api)/ai(+api)/assistant/member | `platform/` |
| mall(+api)/cms/crm | `app/` |
| distribution(+api) | `hosted/` |
| health/worker/case-analysis | `internal/` |

Apply to `members`, `default-members`, and `[workspace.dependencies]`.

- [ ] **Step 3: Grep product path leftovers**

```powershell
rg -n 'path = "crates/modules/forge-module-' --glob '!docs/superpowers/**' --glob '!docs/archive/**'
```

Fix any under `crates/` / `apps/` / `examples/`.

- [ ] **Step 4: Verify metadata**

Run: `cargo metadata -q --format-version 1 --no-deps > $null`

Expected: exit 0.

- [ ] **Step 5: Single commit (only if human authorized)**

```bash
git add crates/modules Cargo.toml
git commit -m "$(cat <<'EOF'
refactor: nest modules under ModuleKind directories

Keep package names; update workspace paths in the same commit so metadata stays buildable.
EOF
)"
```

---

### Task 3: Path consumers + live layout + fail-closed fixes

**Files:**
- Modify: `scripts/check-module-layout.mjs` (live mode)
- Modify: `scripts/check-modules.mjs` (+ fixtures under `scripts/check-modules.fixtures/**/Cargo.toml`)
- Modify: `scripts/check-canonical-architecture.ps1` + `.sh`
- Modify: `scripts/check-standards.ps1` + `.sh`
- Modify: `scripts/check-admin-frontends.mjs`
- Modify: `scripts/check-strip-matrix.ps1`（`check-strip-matrix.sh` 无 modules 路径，**不改**）
- Modify: `scripts/check-ai-cutover.mjs`
- Modify: `scripts/check-agent-runtime-boundaries.mjs`
- Modify: `.github/workflows/ai-gates.yml`
- Modify: `scripts/migrations.lock.json` via `--update-lock`
- Do **not** add a duplicate `check-module-layout.mjs` call in `ci.sh` — wire only via `check-standards.(ps1|sh)`

**Do not touch:** `crates/tools/forge-cli/tests/diagnostics.rs` (string passthrough only).

- [ ] **Step 1: Fix `check-modules.mjs` member resolve**

Replace:

```javascript
function crateMemberPath(crateName) {
  return `crates/modules/${crateName}`;
}
```

With unique match against workspace members:

```javascript
function crateMemberPath(crateName, memberSet) {
  const matches = [...memberSet].filter((m) => {
    const norm = m.replaceAll("\\", "/");
    return (
      norm === `crates/modules/${crateName}` ||
      /^crates\/modules\/[^/]+\/[^/]+$/.test(norm) &&
        norm.endsWith(`/${crateName}`)
    );
  });
  // Prefer nested form; reject 0 or >1 matches
  if (matches.length !== 1) return null;
  return matches[0].replaceAll("\\", "/");
}
```

Update call sites that previously built `crates/modules/${crate}` for `memberSet.has` and `packageVersion(join(ROOT, apiPath))` to use the resolved path. Fail with a clear message if null.

Update `scripts/check-modules.fixtures/*/Cargo.toml` member paths to nested form **or** leave flat only if the resolver still accepts a single match — prefer nesting fixtures to match production.

- [ ] **Step 2: Fix `check-canonical-architecture.(ps1|sh)` fail-open**

For each required cap (`forge-module-system`, `task`, `storage`, `crm`):

```powershell
$hits = Get-ChildItem "crates/modules" -Recurse -Directory -Filter $cap -ErrorAction SilentlyContinue
if (@($hits).Count -ne 1) {
    Add-Violation "expected exactly one crates/modules/**/$cap, found $(@($hits).Count)"
} else {
    $toml = Join-Path $hits[0].FullName "Cargo.toml"
    if (-not (Test-Path $toml)) {
        Add-Violation "missing Cargo.toml for $cap"
    } else {
        # existing extension-dep scan
    }
}
```

Mirror in `.sh` with `find` + count; missing = `add` violation.

- [ ] **Step 3: Update AI scan roots (fail if missing)**

`check-ai-cutover.mjs`:

```javascript
"crates/modules/platform/forge-module-ai/src",
```

`check-agent-runtime-boundaries.mjs`:

```javascript
"crates/modules/platform/forge-module-assistant/src",
```

After updating paths, change walk callers so a configured root that does not exist pushes a violation / `fail(...)`, not an empty scan.

- [ ] **Step 4: Update frontends / strip / ai-gates paths**

`MENU_SEED_GLOBS` → `crates/modules/{platform,app,hosted,internal}/forge-module-...` as in prior plan.

`check-strip-matrix.ps1`:

```powershell
$mallLib = Get-Content -Raw "crates/modules/app/forge-module-mall/src/lib.rs"
$mallRoutes = Get-Content -Raw "crates/modules/app/forge-module-mall/src/routes/mod.rs"
```

`ai-gates.yml`:

```yaml
- "crates/modules/platform/forge-module-assistant/**"
- "crates/modules/platform/forge-module-ai/**"
```

- [ ] **Step 5: Implement live mode in `check-module-layout.mjs`**

- Parse `modules.toml` crate/api map (same regex approach as `check-modules.mjs`).
- Parse workspace members from root `Cargo.toml` (reuse helper from check-modules or duplicate small parser).
- Spawn `cargo run -q -p forge-admin-server --bin export-module-catalog --all-features -- <tmp.json>` (set `CARGO_BUILD_JOBS=2` if unset; capture stderr to sidecar like dep-edges).
- `checkLayout({ modulesRoot: 'crates/modules', catalog, tomlCrates, members })`.
- Non-zero exit on any violation.

- [ ] **Step 6: Wire into `check-standards.ps1` / `.sh`**

Replace flat-root `$allowed` inventory (section 1) with:

```powershell
node scripts/check-module-layout.mjs
if ($LASTEXITCODE -ne 0) { Add-Violation "check-module-layout failed" }
```

Update required ownership paths + Cargo needles to nested paths (platform/system, platform/task, platform/storage, app/crm, internal/health, internal/worker, …).

**Delete** section 10 package-name loop that iterates `$allowed` (L4 covers it). In `check-standards.sh`, **delete** the flat loop at the `for name in "${core_modules[@]}" ...` / `toml="crates/modules/$name/Cargo.toml"` block (~L177–183) — same duty as §10; leaving it yields fail-open after migrate. Ensure no remaining `$allowed` / flat `crates/modules/$cap/Cargo.toml` joins without recursion — section 6 core→crm must resolve via:

```powershell
$dirs = Get-ChildItem "crates/modules" -Recurse -Directory -Filter $cap
```

In `check-standards.sh`: rewrite the flat `for d in crates/modules/*/` allowlist; update every listed path array; remove the package-name loop that used flat paths (lines ~113–118 and ~177–183 region); call `node scripts/check-module-layout.mjs` fail-closed.

- [ ] **Step 7: Refresh migrations lock**

```powershell
node scripts/check-migrations.mjs --update-lock
git diff -- scripts/migrations.lock.json
```

Expected: **only** key strings gain `/platform|/app|/hosted|/internal/`; **every hash unchanged**; entry count unchanged (12 module baselines + host if present).

Then: `node scripts/check-migrations.mjs` → OK.

- [ ] **Step 8: Run gates**

```powershell
node scripts/check-module-layout.mjs --self-test
node scripts/check-module-layout.mjs
node scripts/check-modules.mjs
node scripts/check-migrations.mjs
pwsh scripts/check-canonical-architecture.ps1
pwsh scripts/check-standards.ps1
node scripts/check-admin-frontends.mjs
node scripts/check-ai-cutover.mjs
node scripts/check-agent-runtime-boundaries.mjs
```

Expected: all exit 0.

- [ ] **Step 9: Commit (only if human authorized)**

```bash
git add scripts .github/workflows/ai-gates.yml
git commit -m "$(cat <<'EOF'
ci: enforce kind-nested module paths fail-closed

EOF
)"
```

---

### Task 4: Normative docs (+ MIGRATIONS path-migration note)

**Files:** grep-driven list; at minimum:

- `docs/STANDARDS.md` (§1 + any other flat module path including checklist ~L326)
- `AGENTS.md`, `.cursor/rules/forge-standards.mdc`
- `crates/modules/README.md` (update Path **values**; projection wording)
- `docs/MODULE-AUTHORING.md`, `ARCHITECTURE.md`, `FRONTENDS.md`, `DOMAIN-STRUCTURE.md`, `ROADMAP.md`
- `docs/MIGRATIONS.md` (path-only lock refresh sentence)
- `scripts/ai-authoring/WIRING-CHECKLIST.md`, `scripts/ai-authoring/scenarios/*.md`

Skip: `docs/superpowers/plans/**` historical, `docs/security/*REVIEW*`, archive.

- [ ] **Step 1: Grep live normative surfaces**

```powershell
rg -n 'crates/modules/forge-module-' docs AGENTS.md .cursor/rules scripts/ai-authoring --glob '!docs/superpowers/**' --glob '!docs/archive/**' --glob '!docs/security/**'
```

Update every hit that is still a living instruction.

- [ ] **Step 2: STANDARDS naming block**

```markdown
- Module **路径** = `crates/modules/<kind>/forge-module-<name>/`；**Cargo 包名** = **叶子目录名** = `forge-module-<name>`；**Module id** = `forge.module.<name>`。
- 合同 crate `forge-module-<name>-api` 与 impl 同 `<kind>` 目录。
- 禁止在 `crates/modules/` 根下直接放置 `forge-module-*`；禁止包名 `forge-app-*` / `forge-hosted-*` / `forge-platform-*` / `forge-plugin-*` / `forge-extension-*`。
- 前端 `apps/forge-admin/web/src/modules` ≠ Forge Module 树。
```

- [ ] **Step 3: `docs/MIGRATIONS.md` baseline bullet**

Add after the existing lock sentence:

```markdown
Pure path moves of a baseline file (no content change) may refresh lock **keys**
with `node scripts/check-migrations.mjs --update-lock`; hashes must stay identical.
SQL content edits still require a new versioned migration (ADR-033).
```

- [ ] **Step 4: README Path values + projection note**

Update each Path cell to `crates/modules/<kind>/forge-module-...`. Replace “not a package tree” with navigation/gate projection wording.

- [ ] **Step 5: Commit (only if human authorized)**

```bash
git add docs AGENTS.md .cursor/rules/forge-standards.mdc crates/modules/README.md scripts/ai-authoring
git commit -m "$(cat <<'EOF'
docs: require ModuleKind-nested module paths

EOF
)"
```

---

### Task 5: Full verification

- [ ] **Step 1: Layout + modules + migrations**

```powershell
node scripts/check-module-layout.mjs --self-test
node scripts/check-module-layout.mjs
node scripts/check-modules.mjs
node scripts/check-migrations.mjs
```

- [ ] **Step 2: Dep-edges then standards (cache-friendly)**

```powershell
pwsh scripts/check-dep-edges.ps1
pwsh scripts/check-standards.ps1
pwsh scripts/check-canonical-architecture.ps1
```

- [ ] **Step 3: Host + frontend + AI gates**

```powershell
cargo check -p forge-admin-server
node scripts/check-admin-frontends.mjs
node scripts/check-ai-cutover.mjs
node scripts/check-agent-runtime-boundaries.mjs
```

- [ ] **Step 4: Flat-path smoke**

```powershell
Get-ChildItem crates/modules -Directory | ForEach-Object Name
rg -n 'crates/modules/forge-module-[a-z]' Cargo.toml scripts/check-standards.ps1 scripts/check-standards.sh scripts/check-modules.mjs scripts/check-admin-frontends.mjs scripts/check-strip-matrix.ps1 scripts/check-ai-cutover.mjs scripts/check-agent-runtime-boundaries.mjs scripts/check-canonical-architecture.ps1 scripts/check-canonical-architecture.sh .github/workflows/ai-gates.yml scripts/migrations.lock.json
```

Expected: only four kind dirs; no flat product paths in those files.

- [ ] **Step 5: Mark design spec status `Implemented`** when all green.

---

## Spec coverage

| Spec item | Task |
|-----------|------|
| Nested tree | Task 2 |
| Package/id unchanged | Task 2 |
| L1–L6 Node gate | Tasks 1, 3 |
| migrations.lock refresh | Task 3 |
| check-modules member glob | Task 3 |
| canonical-architecture fail-closed | Task 3 |
| AI scan roots fail-closed | Task 3 |
| Drop standards §10 / `$allowed` safely | Task 3 |
| Docs + MIGRATIONS note + ai-authoring | Task 4 |
| Single buildable migrate commit | Task 2 |
| Full verify | Task 5 |

## Review disposition

| Item | Action |
|------|--------|
| B1 migrations.lock | Task 3 Step 7 |
| B2 check-modules.mjs | Task 3 Step 1 |
| B3 canonical + AI fail-open | Task 3 Steps 2–3 |
| L6 | Task 1 fixture `unknown-crate` + checker |
| §10 `$allowed` | Task 3 Step 6 delete/rewrite |
| Node vs ps1 | **Node** (`check-module-layout.mjs`) |
| Old spec superseded pointer | Done in spec pass |
| Commit granularity | Task 2 merges mv + Cargo.toml |
| Broader doc grep | Task 4 |
| L1 not require all kinds | Spec §5.1 + Task 1 |
| Drop forge-cli diagnostics | Removed from plan |
| README Path column wording | Spec §6 + Task 4 |
| CI order / cache | Task 5 Step 2 dep-edges before standards |
