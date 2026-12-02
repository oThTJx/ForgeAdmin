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

## Named routes and URL generation

- Register reverse-friendly routes with `Router::named(name, method, pattern, handler)`.
- Name format: `resource.action` (product host seeds `host.health` / `host.ready` /
  `host.metrics`).
- Build `UrlGenerator::try_from_router` after assembly; duplicate names fail startup.
- `relative` / `absolute` require exact parameter sets (missing and unused are errors);
  path values are percent-encoded. Patterns must not contain `?`.
- Optional `FORGE_PUBLIC_URL` (scheme + authority) enables absolute URLs; invalid values
  fail config load.
- Redirects, notifications, and emails should call `UrlGenerator` instead of concatenating
  path strings.

## Realtime (SSE / WebSocket)

- `ResponseBody` gained `Stream` and `Upgrade` variants. Idempotency middleware refuses
  to cache streaming / upgrade responses.
- Browser WebSockets use the HttpOnly session cookie; Origin defaults to same-origin.
  Set `FORGE_WS_ALLOWED_ORIGINS` (comma-separated absolute origins) when a separate
  frontend origin must upgrade. Missing / foreign `Origin` fails closed (`403`).
- Production **WSS**: terminate TLS at the edge; Forge still validates Origin. See
  `deploy/README.md` and `docs/ARCHITECTURE.md` for proxy upgrade / SSE buffering notes.

## Templates

| Template | Use |
|----------|-----|
| `templates/minimal-api` | Kernel + Web only |
| `templates/admin-app` | Thin AdminRuntime host |
| `templates/worker-service` | Jobs worker, no HTTP |

Copy a template, adjust path deps or publish versions, then `cargo check`.
