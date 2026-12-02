# Extension infrastructure

Optional crates for application business extensions:

| Crate | Role |
|-------|------|
| `forge-extension-api` | `Extension` trait, `ExtensionManifest`, descriptors, preflight |
| `forge-extension-host` | Registers extensions, runs preflight, returns validated `Module`s |

Kernel and `crates/capabilities/*` must not depend on these crates.
Host apps enable them when composing business extensions.
