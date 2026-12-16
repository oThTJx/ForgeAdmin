---
id: refund-approval
fixture: refund-approval
required_files:
  - crates/modules/app/forge-module-refunds/Cargo.toml
  - crates/modules/app/forge-module-refunds/src/lib.rs
  - bundles/refunds.bundle.toml
required_patterns:
  - "CapabilityBinding"
  - "CapabilityContribution"
  - "EffectClass::Destructive"
  - "IdempotencyClass::Required"
  - "CapabilityKind::Command"
  - "payment.refund"
rejected_patterns:
  - "forge generate"
  - "ExtensionHost"
  - "mini ORM"
  - "AdminResourceSpec::new"
gates:
  - "powershell -File scripts/check-dep-edges.ps1"
---

# No-CRUD refund approval

Command capability with Destructive effect, Required idempotency/audit, and an
approval gate before side effects — **not** an `AdminResourceSpec` CRUD table.

Live Command reference in-tree: `forge-module-distribution` (`distribution.accrue`).
Copy approval obligations from this fixture; copy host wiring from MODULE-AUTHORING.

Optional live evidence: `powershell -File scripts/ai-authoring/check-scenario.ps1 -Scenario refund-approval -RunGates`
