---
id: remove-module
fixture: remove-module
required_files:
  - apps/demo/profile.toml
  - bundles/core.bundle.toml
  - NOTES.md
rejected_patterns:
  - "if module_id =="
  - "ExtensionHost"
gates: []
---

# Remove optional Module

Profile/bundle no longer enables the optional Module; host has no hidden
`if module_id == …` branch.
