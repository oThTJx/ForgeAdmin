---
id: incomplete
fixture: incomplete
required_files:
  - crates/modules/app/forge-module-demo/src/lib.rs
  - bundles/demo.bundle.toml
rejected_patterns:
  - "forge generate"
  - "ExtensionHost"
gates: []
---

# Incomplete (negative)

Deliberately missing required Module sources. The checker must fail.
