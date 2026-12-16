> **Historical.** Completed plan/spec. Paths and commands may be stale; current code and live docs win. Authority: `docs/STANDARDS.md`.

# Spec: Docs / DX hardening

**Status:** Accepted design (2026-12-07)  
**Track:** C — Documentation & developer experience  
**Owner:** Docs / platform  
**Code implementation order:** First among A/B/C (**before** Track B)  
**Non-overlap:** Does **not** flip WebAuthn Stable claims (owned by Track B)

## 1. Objective

Reduce onboarding friction and doc dishonesty without rewriting the product:

1. One clear reading path for Module authors.
2. Remove live-doc “Plan 4A / 3B” jargon in favor of product vocabulary.
3. Harden `check-docs-claims.mjs` for seed/payment/tenant overclaims.
4. Fix Windows-hostile single-path assumptions in frontend docs.

## 2. Decisions

| # | Question | Choice |
|---|----------|--------|
| Q1 | Authority | `STANDARDS.md` remains normative “how”; AUTHORING = shape table; MODULE-AUTHORING = how to write a module |
| Q2 | Dedup method | Delete duplicated rules; replace with links — do not maintain two copies |
| Q3 | Plan jargon | Rewrite live docs only; keep historical numbers under `docs/superpowers/**` |
| Q4 | WebAuthn claims | **Out of scope** — Track B updates bans when assertion ships |
| Q5 | Claims allowlist | Expand carefully; every new ban needs fixture pair |

## 3. Non-goals

- Rewriting all of `docs/superpowers` history.
- Changing runtime behavior or Cargo features.
- Marking WebAuthn Stable / removing “assertion follows” (Track B).
- Collapsing ADR-021/022 into STANDARDS.
- Removing dual PS/Bash scripts (document preference only).

## 4. Current friction (evidence)

- Overlap: `AGENTS.md`, `STANDARDS.md`, `AUTHORING.md`, `MODULE-AUTHORING.md` all restate Module/Bundle/Contribution rules.
- Live jargon: `docs/AUTHORING.md` and `docs/ADR/022-contribution-contract-metadata.md` still say “Plan 4A / 3B”.
- Claims gate: narrow ban list; allowlist omits some high-traffic docs (`STANDARDS.md`, `STABILITY.md`, `FRONTENDS.md`, `AI-COLLABORATION.md`).
- `docs/FRONTENDS.md` shows `PG_BIN=/d/software/PostgreSQL/bin` as if canonical.

## 5. Target reading path

```text
GETTING-STARTED.md
  → STANDARDS.md §0 vocabulary + ownership
  → AUTHORING.md          (decision table only: which shape)
  → MODULE-AUTHORING.md   (how to implement the chosen shape)
  → TESTING.md            (how to prove it)
```

`AGENTS.md` becomes a **short router** (links + hard forbids), not a second STANDARDS.

### 5.1 File-level edits

| File | Action |
|------|--------|
| `AGENTS.md` | Trim duplicated norms to bullets + links into STANDARDS |
| `docs/AUTHORING.md` | Keep decision table; replace Plan 4A/3B with Projection / Capability ToolSource; link STANDARDS for layout |
| `docs/MODULE-AUTHORING.md` | Remove repeated vocabulary essay; link STANDARDS §0–2; keep code-shaped guidance |
| `docs/ADR/022-…md` | Replace “Plan 4A projections” phrasing with product terms; footnote historical plan ids once |
| `docs/FRONTENDS.md` | Multi-path Postgres/bin discovery; no single hard-coded `PG_BIN` |
| `docs/README.md` | Show the reading path above |

### 5.2 Claims hardening (C-owned)

Expand `LIVE_ALLOWLIST` to include at least:

- `docs/STANDARDS.md`
- `docs/STABILITY.md`
- `docs/FRONTENDS.md`
- `docs/AI-COLLABORATION.md`
- `AGENTS.md`

Add bans (examples; plan locks exact regexes):

- Claiming multi-tenant SaaS is “complete” / “production default” while host sample absent (until B lands — phrase as “full SaaS tenancy”).
- Claiming sample orders/CRM “always seeded” (already partially covered).
- Claiming payment webhooks always settle in production (already covered — keep).
- Claiming “no learning curve” / “zero config production” style fluff if it appears.

**Do not** change the existing WebAuthn-stable ban in Track C (B will rewrite it).

Add fixtures under `scripts/check-docs-claims.fixtures/` for each new ban.

## 6. Acceptance

| ID | Criterion |
|----|-----------|
| C1 | `docs/README.md` + `AGENTS.md` show single reading path |
| C2 | `rg "Plan 4A|Plan 3B" docs/AUTHORING.md docs/ADR/022-contribution-contract-metadata.md` empty (or only historical footnote) |
| C3 | `node scripts/check-docs-claims.mjs` green; new fixtures pass `--fixture` |
| C4 | `FRONTENDS.md` has no sole hard-coded `PG_BIN=/d/software/...` requirement |
| C5 | No WebAuthn STABILITY flip in Track C commits |
| C6 | `scripts/check-docs-links.mjs` still green |

## 7. Risks

| Risk | Mitigation |
|------|------------|
| Over-trimming AGENTS loses AI-critical forbids | Keep hard forbid list verbatim; only move explanations |
| Claims false positives | Narrow regex + fixtures |
| Authors still open superpowers plans first | README “Current Program” points to live docs first |

## 8. Relationship

- Complements Tracks A/B by clearing narrative debt before large refactors.
- Must merge **before** Track B doc flips to avoid conflicting claim edits on the same lines — coordinate: C does not touch WebAuthn status sentences except obvious dead links.
