---
audience: developer
status: active
title: Kernel
---

# Kernel

Process and composition primitives. Must not depend on HTTP, SQL, or product plugins.

| Crate | Responsibility |
|-------|----------------|
| `forge-kernel` | Unified kernel: `core` (errors, cancel, authz), `lifecycle`, `module`, `config`, `context`, `hot_swap`, `runtime` |

Import modules as `forge_kernel::core`, `forge_kernel::module`, etc.

Typed startup services are host-owned (`HostServices`); there is no kernel DI layer (ADR-025).
