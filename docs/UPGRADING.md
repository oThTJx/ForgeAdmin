# Upgrading Forge

This guide covers durable format and contract changes. Prefer explicit rejection
over silent dual-read when a major format is unknown.

## Agent run format

- Current: `AGENT_RUN_FORMAT = 1` (`forge_contracts::agent`).
- Loading an unknown `format_version` fails with `UnknownFormatVersion`.
- Resume path: serialize with `AgentRunState::to_json`, restore with
  `AgentRunState::from_json`.
- Tests: `cargo test -p forge-contracts --test upgrade_formats`.

## Admin specification

- Current: `ADMIN_SPEC_VERSION = 1` (Stable v1).
- Canonical artifact: `packages/admin-spec/admin-schema.json`.
- Drift gate: `scripts/ci.sh` regenerates and `cmp`s the committed schema.
- Regenerate:
  `cargo run -p forge-admin-server --bin export-admin-schema -- packages/admin-spec/admin-schema.json`.

## Extension manifest

- Current schema: `forge.extension/v1`.
- Unknown `schema_version` fails deserialize / `ExtensionManifest::validate`.
- Remote extensions additionally require signed checksum + capability tokens
  (`forge-extension-remote`).
- Tests: `cargo test -p forge-extension-api --test upgrade_manifest`.

## Migrations

- Applied SQL checksums are immutable; `forge migrate check` rejects edits.
- Host applies extension migrations; remote extensions never receive `PgPool`.

## Templates

| Template | Use |
|----------|-----|
| `templates/minimal-api` | Kernel + Web only |
| `templates/admin-app` | Thin AdminRuntime host |
| `templates/worker-service` | Jobs worker, no HTTP |

Copy a template, adjust path deps or publish versions, then `cargo check`.
