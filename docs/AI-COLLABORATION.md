---
audience: developer
status: active
title: AI collaboration guide
---

# AI collaboration guide

This repository is designed for AI-assisted implementation with human review.
The goal is not to maximize generated code; it is to make every change
traceable, conventional, testable, and easy to hand off.

## Source-of-truth order

Read in this order:

1. [`STANDARDS.md`](STANDARDS.md): normative layout, composition, authz, and
   frontend rules. This file wins on conflict.
2. [`AGENTS.md`](../AGENTS.md): repository entry rules (a compressed projection
   of STANDARDS, not a second protocol).
3. [`AUTHORING.md`](AUTHORING.md): choose CRUD, command, job, event, adapter, or
   tool projection.
4. [`PLATFORM-CONTRACTS.md`](PLATFORM-CONTRACTS.md): ownership and dependency
   layers.
5. Relevant current ADR and operational guide.

`docs/archive/` is historical context. `docs/superpowers/` holds active plans and
specs; a completed plan moves to `docs/archive/superpowers/`. Do not treat a
plan checkbox as proof that the current checkout, branch, or feature set behaves
as described.

## Start-of-session protocol

Before editing:

1. Inspect `git status` and identify user-owned changes.
2. Read the files that define the requested behavior.
3. Locate the nearest working example and tests.
4. State the change shape and acceptance evidence.
5. Keep unrelated dirty files untouched.

Useful discovery commands:

```powershell
git status --short
rg --files -g "*.rs" -g "*.ts" -g "*.tsx" -g "*.toml"
rg -n "<symbol or behavior>" crates apps docs scripts
cargo run -p forge-admin-server --bin forge-admin -- --check-profile
cargo run -p forge-admin-server --bin forge-admin -- --list-modules
```

## Task packet

Convert a vague request into a short packet before implementation:

```text
Goal:
User-visible outcome:
In scope:
Out of scope:
Shape: CRUD | Command | Job | Event | Adapter | Projection | Docs
Authoritative docs:
Expected files:
Tests / evidence:
Risks:
Rollback:
```

For small documentation or mechanical fixes, this can remain a compact mental
model. For cross-layer work, keep it in the plan or handoff.

## Shape selection

Use [`AUTHORING.md`](AUTHORING.md) as the decision table. In short:

- Simple data lifecycle: Admin resource + provider in a Module.
- Business operation without a table: Capability Command.
- Long-running isolated work: Job or durable Run.
- Cross-module asynchronous integration: Event/outbox consumer.
- External driver: adapter behind a contract.
- Tool or UI exposure: projection over an existing contract.

Do not invent a second path because it is faster in one file. Duplicate policy,
schema, DI, or tool definitions create the failures the architecture is designed
to prevent.

## Implementation rules

- Follow the five-noun vocabulary: Module, Bundle, Profile, Seam, Contribution.
- Put cross-module contracts in `-api` crates and keep implementations private.
- Declare Resource, Action, Field, and Scope; default deny.
- Use typed Contributions instead of host-specific assembly functions.
- Reuse the single request DI graph.
- Keep migrations append-only and checksum-stable in production.
- Generate the Admin schema from real Module descriptors and resources.
- Add tests for denial, idempotency, side effects, and feature stripping where
  relevant.

## Documentation update matrix

A change is not complete until its documentation impact is decided.

| Change | Update |
|--------|--------|
| New command or setup path | [`GETTING-STARTED.md`](GETTING-STARTED.md) |
| New env var, profile key, or feature | [`CONFIGURATION.md`](CONFIGURATION.md) and `.env.example` if applicable |
| New Module shape or Contribution | [`MODULE-AUTHORING.md`](MODULE-AUTHORING.md) and relevant STANDARDS section |
| AI runtime surface or gateway ops | [`AI-PLATFORM.md`](AI-PLATFORM.md), [`ops/AI-MODEL-GATEWAY.md`](ops/AI-MODEL-GATEWAY.md) |
| New test tier or release gate | [`TESTING.md`](TESTING.md) |
| New common failure mode | [`TROUBLESHOOTING.md`](TROUBLESHOOTING.md) |
| Stable API or wire-format change | [`STABILITY.md`](STABILITY.md), [`UPGRADING.md`](UPGRADING.md), `CHANGELOG.md` |
| Operational procedure | `docs/ops/` |
| Release process change | [`RELEASE.md`](RELEASE.md) |

If no document needs to change, record why in the handoff rather than leaving the
question implicit.

## Verification protocol

Choose evidence based on the changed surface:

| Surface | Minimum evidence |
|---------|------------------|
| Documentation | `node scripts/check-docs-links.mjs` |
| Rust type/wiring | targeted `cargo check` / `cargo test` |
| Module composition | profile inspection + module/dependency/standard gates |
| Admin resource | host tests + schema export + frontend checks |
| Frontend | lint, typecheck, tests, build, isolation gate |
| AI behavior | deterministic eval plus denial/approval/idempotency assertions |
| Migration | append-only checksum test and disposable-PG integration |

Do not claim completion from a command you did not run. Distinguish passed,
skipped, unavailable, and not attempted.

## Guardrails

### Source control

- Never reset, checkout, or overwrite files you did not create without explicit
  authorization.
- Do not “clean up” unrelated user changes.
- Do not use destructive filesystem operations to resolve test debris.
- Keep generated artifacts only when the repository convention tracks them.

### Security

- Do not print secrets from `.env`, process environments, vault payloads, or
  session cookies.
- Use redacted samples in diagnostics.
- Do not weaken authorization to make a test pass.
- Do not let a generated UI or AI tool call become a second policy authority.

### Architecture

- Do not revive Extension/plugins/capabilities package trees.
- Do not add a second HTTP DI graph.
- Do not hand-write a second catalog or seam map.
- Do not move business logic into the Profile host.
- Do not use `docs/superpowers/` history as a substitute for current source.

### Claims

- Name the exact command and result.
- Call a skipped integration suite skipped.
- Call a dry-run a dry-run.
- State the remaining risk when a live provider, browser, proxy, or external
  system was not exercised.

## Handoff template

```text
Outcome:
Changed:
  - path: what changed
Verified:
  - command: result
Not verified:
  - condition / reason
Docs updated:
Risks or follow-ups:
```

The handoff should let a reviewer reproduce the result without reading the
entire implementation transcript.
