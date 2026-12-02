# Host-owned business extensions

Sample / product business extensions for Forge Admin:

| Crate | Extension ID | Host feature |
|-------|--------------|--------------|
| `forge-admin-orders` | `forge.extension.orders` | `orders` (default) |
| `forge-admin-crm` | `forge.extension.crm` | `crm` (default) |

Implement `forge_extension_api::Extension`, declare contributions in the
manifest, and register through `ExtensionHost` in `apps/forge-admin/server`.
Schema for these samples is owned by host migrations.
