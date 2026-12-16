> **Historical.** Completed plan/spec. Paths and commands may be stale; current code and live docs win. Authority: `docs/STANDARDS.md`.

﻿# Docs / DX Hardening Implementation Plan

> **Tenancy naming (post ADR-031):** claim-ban reasons that said “attribute
> tenant mode is optional” / `FORGE_TENANT_MODE=required` are obsolete; live
> gate text is in `scripts/check-docs-claims.mjs` (`single|multi`).

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Ship a single Module-author reading path, scrub live Plan 4A/3B jargon, harden docs-claims (without WebAuthn status flips), and fix FRONTENDS Postgres path docs.

**Architecture:** Edit live docs as the product surface; keep `docs/superpowers/**` historical numbering; extend `check-docs-claims.mjs` allowlist + bans with fixtures.

**Tech Stack:** Markdown, Node (`scripts/check-docs-claims.mjs`, `check-docs-links.mjs`).

**Spec:** `docs/superpowers/specs/2026-12-07-docs-dx-hardening-design.md`

## Global Constraints

- Vocabulary: Module / Bundle / Profile / Seam / Contribution only.
- Do **not** flip WebAuthn Beta→Stable or edit `check-docs-claims` WebAuthn-stable ban (Track B).
- Do **not** change runtime code or Cargo features.
- Do not commit unless the user explicitly asks.
- Verify: `node scripts/check-docs-claims.mjs`, `node scripts/check-docs-links.mjs`.

## File map

| Path | Role |
|------|------|
| `AGENTS.md` | Short router + hard forbids |
| `docs/README.md` | Reading path |
| `docs/AUTHORING.md` | Decision table; product projection vocabulary |
| `docs/MODULE-AUTHORING.md` | Implementation guidance; link STANDARDS |
| `docs/ADR/022-contribution-contract-metadata.md` | Drop Plan 4A phrasing |
| `docs/FRONTENDS.md` | Multi-path PG tooling |
| `scripts/check-docs-claims.mjs` | Allowlist + bans |
| `scripts/check-docs-claims.fixtures/*` | New fixtures |

---

### Task 1: Reading path in README + AGENTS

**Files:**
- Modify: `docs/README.md`
- Modify: `AGENTS.md`

- [x] **Step 1: Add reading path block to `docs/README.md` near the top**

Insert (adapt to existing tone):

```markdown
## Module author reading path

1. [GETTING-STARTED.md](GETTING-STARTED.md) — boot
2. [STANDARDS.md](STANDARDS.md) §0 — vocabulary and ownership (normative)
3. [AUTHORING.md](AUTHORING.md) — which shape to use
4. [MODULE-AUTHORING.md](MODULE-AUTHORING.md) — how to implement
5. [TESTING.md](TESTING.md) — how to prove it
```

- [x] **Step 2: Trim `AGENTS.md` Hard rules / Product sections**

Keep the forbid bullets and crate layout one-liners. Replace multi-paragraph restatements of STANDARDS with:

```markdown
Normative detail: [`docs/STANDARDS.md`](docs/STANDARDS.md).
Shape choice: [`docs/AUTHORING.md`](docs/AUTHORING.md).
Module how-to: [`docs/MODULE-AUTHORING.md`](docs/MODULE-AUTHORING.md).
```

- [x] **Step 3: Verify links**

Run: `node scripts/check-docs-links.mjs`  
Expected: exit 0

- [ ] **Step 4: Commit (optional)**

```bash
git add AGENTS.md docs/README.md
git commit -m "$(cat <<'EOF'
docs: add module-author reading path and slim AGENTS router

EOF
)"
```

---

### Task 2: Scrub Plan jargon from live AUTHORING + ADR-022

**Files:**
- Modify: `docs/AUTHORING.md`
- Modify: `docs/ADR/022-contribution-contract-metadata.md`

- [x] **Step 1: Rewrite AUTHORING projection column**

Replace phrases like `Plan 4A Admin projection` / `Plan 4A` / `3B` with:

| Old | New |
|-----|-----|
| Plan 4A Admin projection | Admin Projection (`AdminResourceContribution` / catalog binding) |
| via Plan 4A | via Admin / Agent Projection |
| Plan 4A `capability_tools` | Capability ToolSource / `invoke_capability_tool` |
| Consume adapter in 3B | MCP / assistant consume the same Capability binding |

- [x] **Step 2: ADR-022 live sentence**

Change wording akin to “Prefer catalog bindings (Plan 4A projections)” to:

```markdown
Prefer catalog Capability bindings exposed through Admin / Agent / MCP
Projections for new tools. (Historical program label: Plan 4A.)
```

- [x] **Step 3: Grep gate**

Run:

```powershell
rg "Plan 4A|Plan 3B" docs/AUTHORING.md docs/ADR/022-contribution-contract-metadata.md
```

Expected: no matches **or** only the single historical footnote line containing `Historical program label`.

- [ ] **Step 4: Commit (optional)**

```bash
git add docs/AUTHORING.md docs/ADR/022-contribution-contract-metadata.md
git commit -m "$(cat <<'EOF'
docs: replace Plan 4A/3B jargon with Projection vocabulary

EOF
)"
```

---

### Task 3: Dedupe MODULE-AUTHORING against STANDARDS

**Files:**
- Modify: `docs/MODULE-AUTHORING.md`

- [x] **Step 1: Replace opening vocabulary essay**

At top, after title, use:

```markdown
Normative vocabulary and ownership: [`STANDARDS.md`](STANDARDS.md) §0–2.
Shape selection: [`AUTHORING.md`](AUTHORING.md).
This guide covers implementation patterns only.
```

Delete duplicated “Module / Bundle / Profile must…” paragraphs that copy STANDARDS verbatim (keep unique code samples and Contribution examples).

- [x] **Step 2: Links check**

Run: `node scripts/check-docs-links.mjs`  
Expected: exit 0

- [ ] **Step 3: Commit (optional)**

```bash
git add docs/MODULE-AUTHORING.md
git commit -m "$(cat <<'EOF'
docs: dedupe MODULE-AUTHORING against STANDARDS

EOF
)"
```

---

### Task 4: FRONTENDS Postgres path DX

**Files:**
- Modify: `docs/FRONTENDS.md`

- [x] **Step 1: Replace hard-coded PG_BIN**

Find `PG_BIN=/d/software/PostgreSQL/bin` (or similar) and replace the local-dev snippet with:

```markdown
Set `PG_BIN` to your PostgreSQL `bin` directory when it is not on `PATH`
(examples: `C:\Program Files\PostgreSQL\16\bin`, `/usr/lib/postgresql/16/bin`).
If `psql` / `pg_isready` are already on `PATH`, omit `PG_BIN`.
```

Keep the `bash scripts/dev-admin-stack.sh` (or PowerShell twin) invocation.

- [x] **Step 2: Grep gate**

Run: `rg "PG_BIN=/d/software" docs/FRONTENDS.md`  
Expected: no matches

- [ ] **Step 3: Commit (optional)**

```bash
git add docs/FRONTENDS.md
git commit -m "$(cat <<'EOF'
docs: document portable PostgreSQL bin discovery for Admin frontend

EOF
)"
```

---

### Task 5: Harden check-docs-claims (non-WebAuthn)

**Files:**
- Modify: `scripts/check-docs-claims.mjs`
- Create: `scripts/check-docs-claims.fixtures/saas-tenant-overclaim.md`
- Create: `scripts/check-docs-claims.fixtures/ok-tenant.md` (if needed by fixture runner)
- Modify fixture runner paths as required by existing `--fixture` convention

- [x] **Step 1: Extend LIVE_ALLOWLIST**

Add:

```js
  "docs/STANDARDS.md",
  "docs/STABILITY.md",
  "docs/FRONTENDS.md",
  "docs/AI-COLLABORATION.md",
  "AGENTS.md",
```

- [x] **Step 2: Add bans (keep WebAuthn ban unchanged)**

```js
  {
    re: /full\s+SaaS\s+multi-?tenancy\s+is\s+(complete|production[- ]ready|default)/i,
    reason:
      "Tenant is a mandatory dimension (single|multi); do not claim full SaaS multi-tenancy is the default product path",
  },
  {
    re: /zero[- ]config\s+production\s+deployment/i,
    reason: "Production requires explicit secrets and profile configuration",
  },
  // Keep existing sample-seed / payment bans; if missing, ensure this remains:
  // /sample\s+(orders?|crm)\s+rows?\s+are\s+always\s+seeded/i
```

- [x] **Step 3: Add failing fixture content**

`saas-tenant-overclaim.md`:

```markdown
# Bad
Full SaaS multi-tenancy is production-ready.
```

`always-seeded-overclaim.md` (if seed ban not already fixture-covered):

```markdown
# Bad
Sample orders rows are always seeded.
```

Wire `--fixture` names to expect failure (mirror existing `overclaim` fixture pattern in the script).

- [x] **Step 4: Run gates**

```powershell
node scripts/check-docs-claims.mjs --fixture saas-tenant-overclaim
node scripts/check-docs-claims.mjs
node scripts/check-docs-links.mjs
```

Expected: fixture fails as designed; live scan exit 0 (fix any accidental live hits first).

- [ ] **Step 5: Commit (optional)**

```bash
git add scripts/check-docs-claims.mjs scripts/check-docs-claims.fixtures
git commit -m "$(cat <<'EOF'
chore: harden docs-claims allowlist and tenant/zero-config bans

EOF
)"
```

---

## Spec coverage

| Spec ID | Task |
|---------|------|
| C1 | Task 1 |
| C2 | Task 2 |
| C3 | Task 5 |
| C4 | Task 4 |
| C5 | Global Constraints |
| C6 | Tasks 1–5 link checks |

## Execution handoff

After this plan: implement Track B (`2026-12-07-enterprise-auth-tenancy.md`), then Track A.
