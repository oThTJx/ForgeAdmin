---
audience: developer
status: active
title: Runtime capabilities
---

# Runtime capabilities

Framework features used by hosts and modules. Prefer depending on these over
adapters when writing portable logic.

| Crate | Responsibility |
|-------|----------------|
| `forge-data` | Query / executor / migration contracts |
| `forge-auth` | Users, sessions, passwords |
| `forge-admin-runtime` | Resource / policy / CRUD / audit (library — not the product app) |
| `forge-jobs` | Job queue + worker |
| `forge-agent` | Agent run/tool surface |
| `forge-obs` | Tracing / OTLP helpers |
| `forge-seed` | Named, checksummed product seeders |

HTTP helpers live in `crates/adapters/forge-web-axum` (Axum/Tower only; ADR-025).
The deployable admin product is `apps/forge-admin`.
