---
id: dictionary-crud
fixture: dictionary-crud
required_files:
  - crates/modules/forge-module-dictionary/Cargo.toml
  - crates/modules/forge-module-dictionary/src/lib.rs
  - bundles/dictionary.bundle.toml
required_patterns:
  - "AdminResourceSpec"
  - "AdminResourceContribution"
  - "ResourceProviderContribution"
  - "PermissionContribution"
  - "MenuContribution"
  - "forge.module.dictionary"
rejected_patterns:
  - "forge generate"
  - "ExtensionHost"
  - "forge-extension-"
  - "ContainerBuilder"
  - "CapabilityKind::Command"
gates:
  - "powershell -File scripts/check-dep-edges.ps1"
---

# Dictionary CRUD

Add a basic dictionary Admin resource Module with Resource/Action/Field/Scope
declarations and Contribution-only registration.

Live golden paths: `forge-module-orders` / `forge-module-crm`.
Follow `scripts/ai-authoring/WIRING-CHECKLIST.md` for host wiring.

Optional live evidence: `powershell -File scripts/ai-authoring/check-scenario.ps1 -Scenario dictionary-crud -RunGates`
