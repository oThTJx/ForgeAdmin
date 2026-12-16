---
id: event-consumer
fixture: event-consumer
required_files:
  - crates/modules/app/forge-module-ledger/Cargo.toml
  - crates/modules/app/forge-module-ledger/src/lib.rs
  - crates/modules/app/forge-module-ledger/src/consumer.rs
  - bundles/ledger.bundle.toml
required_patterns:
  - "forge.module.ledger"
  - "event_id"
  - "at-least-once"
  - "dedupe"
rejected_patterns:
  - "forge generate"
  - "ExtensionHost"
  - "free SQL"
  - "AdminResourceSpec"
gates: []
---

# Event consumer

Outbox/listener Contribution with idempotent handler. Not an Admin resource by
default. Live pattern: messaging / jobs outbox consumers; keep handlers
at-least-once safe via `event_id` dedupe.
