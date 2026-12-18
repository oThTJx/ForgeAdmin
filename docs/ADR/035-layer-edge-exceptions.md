# ADR-035: Layer-edge exceptions, tracked instead of hidden

Status: Accepted (2026-12-18)
Date: 2026-12-18

## Context

ADR-001 fixes a dependency partial order between the core layers, and
`docs/PLATFORM-CONTRACTS.md` names the authority for each edge. The gate that
enforces it (`scripts/check-dep-edges.ps1` and its `.sh` twin) used to enumerate
twelve banned pairs, so most real edges were never inspected. It now enforces an
allowed-edge matrix from `scripts/dep-edges.rules.json`: an edge is legal only
when the dependency's layer is listed for the depending layer, and everything
else fails.

Turning that matrix on surfaced 28 edges that are legal by history but illegal
by law. The choice is not "keep the matrix" versus "widen it": widening it
silently would erase the rule, while failing forever would block every release.
The remaining option is to record each tolerated edge as an explicit,
machine-printed debt entry.

## Decision

1. The layer matrix stays strict. The allowlist is the only way to permit an
   exceptional edge, and every entry must carry a `reason` and an `adr`.
2. The gate prints the full allowlist on every run. Debt is visible in CI output,
   not buried in a comment.
3. An allowlist entry whose edge no longer exists fails the check, so the list
   shrinks itself when the underlying work lands.
4. The exceptions are grouped into four classes, each with a different follow-up:

   - **runtime → adapter (9 edges).** Runtime crates ship an optional adapter
     implementation behind a Cargo feature (for example
     `forge-jobs/postgres = ["dep:forge-data-postgres"]`). The layer edge exists
     only when that feature is enabled; the abstract path stays adapter-free.
     Follow-up: keep the feature-gated shape and never let the edge become
     unconditional.
   - **runtime → compose / runtime → module-api / module → compose (8 edges).**
     Profile-resolution helpers and the `ai-api` contract crate are consumed
     directly by runtime/model crates. Follow-up: invert these — move the helper
     into `forge-contracts`, or make the consumer depend on the contract rather
     than the module API.
   - **adapter → module-api, plus one dev-only adapter → module (8 edges).**
     Provider port traits for messaging, payment and integrations live in the
     owning module's `-api` crate, and a contract test reuses that module's
     memory implementation as a fixture. Follow-up: relocate those ports to
     `forge-contracts` so adapters depend on contracts only. This is the largest
     of the four and is scheduled as its own change.
   - **testing / tool (3 edges).** The conformance suite assembles the whole
     application, and the CLI's `inspect` command demonstrates one concrete
     module descriptor. Follow-up: drive `inspect` from the generated registry
     so the CLI stops naming a module crate.

## Consequences

- The dependency gate is green while the debt is explicit, reviewable and
  self-clearing.
- Adding a new exception requires editing this ADR and the rules file in the same
  change; an exception without a reason or ADR reference fails the gate.
- The port relocation (class 3) is the highest-value follow-up: it also removes
  the `adapter → module` direction that ADR-001 was written to forbid.