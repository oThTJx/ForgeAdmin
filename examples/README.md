# Examples

Thin capability demos. **Not** the Forge Admin product.

| Example | What it shows |
|---------|----------------|
| `minimal-kernel` | Kernel boot only |
| `forge-api` | Consumer depends only on umbrella `forge` |
| `golden-path` | Auth + AdminRuntime HTTP smoke on `:3010` |
| `agent-cli` / `jobs-cli` | Agent / jobs CLIs |
| `admin-agent` | AdminRuntime notes + AgentRunState resume |
| `remote-extension` | Remote-kind ExtensionManifest (no DB) |

Templates (copy out of tree): `templates/minimal-api`, `templates/admin-app`, `templates/worker-service`.

Shipable middle-office product: `apps/forge-admin` (`:5180` / `:3020`).
