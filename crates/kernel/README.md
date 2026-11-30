# Kernel

Process and composition primitives. Must not depend on HTTP, SQL, or product plugins.

| Crate | Responsibility |
|-------|----------------|
| `forge-kernel` | Unified kernel: `core` (errors, cancel, authz), `di`, `lifecycle`, `module`, `config`, `context` |

Import modules as `forge_kernel::core`, `forge_kernel::di`, etc.
