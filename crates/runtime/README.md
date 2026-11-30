# Runtime capabilities

Framework features used by hosts and plugins. Prefer depending on these over adapters when writing portable logic.

| Crate | Responsibility |
|-------|----------------|
| `forge-web` | HTTP-agnostic router / middleware |
| `forge-data` | Query / executor / migration contracts |
| `forge-auth` | Users, sessions, passwords |
| `forge-admin-runtime` | Resource / policy / CRUD / audit (library — not the product app) |
| `forge-jobs` | Job queue + worker |
| `forge-agent` | Agent run/tool surface |
| `forge-obs` | Tracing / OTLP helpers |

The deployable admin product is `apps/forge-admin`.
