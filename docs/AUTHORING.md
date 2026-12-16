---
audience: developer
status: active
title: AI authoring decision guide
---

# AI authoring decision guide

Use this when adding product behavior. Prefer conventions + typed Contributions
over generators. There is **no** `forge generate <resource>` authority.

Normative layout: [`STANDARDS.md`](STANDARDS.md), [`AGENTS.md`](../AGENTS.md),
[`ADR-021`](ADR/021-module-bundle-profile.md), [`ADR-022`](ADR/022-contribution-contract-metadata.md).

## Decision scenarios

| Shape | Put it here | Contracts / tests | Policy | Projection |
|-------|-------------|-------------------|--------|------------|
| **Simple CRUD** | `forge-module-<name>` AdminResource + ResourceProvider | Resource/Action/Field/Scope declare; soft-delete / optimistic lock as configured; module + AdminRuntime tests | `{resource}.{action}` + scopes | Legacy `AdminResourceContribution` (compatibility) or Admin Projection (`AdminResourceContribution` / catalog binding) |
| **Custom command** | CapabilityBinding (Command) on the Module Contribution | Descriptor effect/idempotency/audit; binding invoker unit test | CapabilityPolicy permissions | Optional Admin action / Agent tool via Admin / Agent Projection — **do not** duplicate policy. Live golden: `distribution.accrue` |
| **Approval workflow** | Command with Mutating/Destructive effect + Agent/Admin approval gate | Invoke denied before handler without approval; idempotency Required for Destructive | Same CapabilityPolicy | Agent `ApprovalRequirement`; never open handler span on deny. Fixture: `scripts/ai-authoring/fixtures/refund-approval` |
| **Background job** | `JobHandlerContribution` + `provides("jobs.*")` | Job registry once; worker idle / cancel tests | Job permission on definition | `--role worker` profile; no HTTP |
| **Event consumer** | Outbox / listener Contribution; Event capability if catalogued | Idempotent handler; lease / at-least-once tests | Actor validation when applicable | Not an Admin resource by default |
| **Storage / provider adapter** | Adapter crate under `crates/adapters/` | Contract trait in `forge-contracts`; adapter tests | Host wires ObjectStore / provider once | No Module-local second store |
| **Agent Tool projection** | Capability ToolSource / `invoke_capability_tool` | Tool name = capability id; deny before side effects | Re-check via catalog binding | MCP / assistant consume the same Capability binding; **no** parallel ToolSpec |

## Required for every change

1. Module id `forge.module.*`; Cargo name = directory.
2. Contributions only (no public host-assembly free functions).
3. Seam `provides`/`requires` match real `Module::descriptor`.
4. Profile enable without Cargo feature → fail closed.
5. Migrations via `MigrationContribution` when schema changes.
6. Run module-focused tests + `forge-conformance` / `forge inspect --json` when touching composition.

## Anti-goals (reject in review)

- [ ] Hidden host `if module_id == …` business branches for optional Modules
- [ ] Descriptor-only “capabilities” that never contribute a CapabilityBinding
- [ ] Hand-written second Seam / catalog map beside `Module::descriptor`
- [ ] Generated files as the source of truth (schemas are derived + checked in)
- [ ] `forge generate` / Filament Form DSL / mini ORM revival
- [ ] `forge_kernel::di` / `Container` / `Inject` / TypeId service locator revival
- [ ] Hard-coded upstream model names (call `AiGateway` with a RouteKey)
- [ ] MCP / Agent tools that bypass `AdminPolicy` / Capability binding audit

## Evidence hooks

- Module kit: `cargo test -p forge-conformance --test module`
- Inspect: `cargo run -p forge-cli -- inspect --json` (`inspect_schema_version: 1`)
- Authoring harness: `powershell -File scripts/ai-authoring/check-scenario.ps1 -Scenario AllFixtures`
- Wiring checklist: [`scripts/ai-authoring/WIRING-CHECKLIST.md`](../scripts/ai-authoring/WIRING-CHECKLIST.md)
- Capability catalog: host preflight after Contributions; discover via `forge inspect --json`
- Diagnostics: `cargo test -p forge-cli --test diagnostics`
- Projections: `forge-admin-runtime` projection + `forge-agent` capability_tools suites
