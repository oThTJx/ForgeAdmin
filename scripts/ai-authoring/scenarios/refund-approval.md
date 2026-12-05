---
id: refund-approval
fixture: refund-approval
required_files:
  - crates/modules/forge-module-refunds/Cargo.toml
  - crates/modules/forge-module-refunds/src/lib.rs
  - bundles/refunds.bundle.toml
rejected_patterns:
  - "forge generate"
  - "ExtensionHost"
  - "mini ORM"
gates: []
---

# No-CRUD refund approval

Command capability with Mutating/Destructive effect, approval gate, and
idempotency — not an AdminResourceSpec CRUD table.
