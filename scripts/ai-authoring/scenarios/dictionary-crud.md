---
id: dictionary-crud
fixture: dictionary-crud
required_files:
  - crates/modules/forge-module-dictionary/Cargo.toml
  - crates/modules/forge-module-dictionary/src/lib.rs
  - bundles/dictionary.bundle.toml
rejected_patterns:
  - "forge generate"
  - "ExtensionHost"
  - "forge-extension-"
  - "ContainerBuilder"
gates: []
---

# Dictionary CRUD

Add a basic dictionary Admin resource Module with Resource/Action/Field/Scope
declarations and Contribution-only registration.
