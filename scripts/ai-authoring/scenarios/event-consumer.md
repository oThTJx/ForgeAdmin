---
id: event-consumer
fixture: event-consumer
required_files:
  - crates/modules/forge-module-ledger/Cargo.toml
  - crates/modules/forge-module-ledger/src/lib.rs
  - crates/modules/forge-module-ledger/src/consumer.rs
  - bundles/ledger.bundle.toml
rejected_patterns:
  - "forge generate"
  - "ExtensionHost"
  - "free SQL"
gates: []
---

# Event consumer

Outbox/listener Contribution with idempotent handler. Not an Admin resource by
default.
