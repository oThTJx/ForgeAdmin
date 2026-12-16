---
audience: security
status: active
title: Security policy
---

# Security policy

Forge handles authentication, authorization, sessions, audit, object storage,
integration secrets, and optional AI tools. Security reports should be handled
privately until a fix and disclosure plan are ready.

## Reporting a vulnerability

Prefer the repository host's private vulnerability reporting or security advisory
workflow. If that is unavailable, contact a maintainer through a private channel
and ask for a secure reporting path.

Do not open a public issue containing:

- exploit steps against a live deployment
- credentials, tokens, cookies, or vault data
- customer or tenant data
- provider API keys
- an unpatched privilege-escalation, data-isolation, or injection mechanism

Include, privately:

- affected version or commit
- deployment shape and relevant features
- impact and required preconditions
- minimal reproduction with secrets redacted
- whether a public deployment is currently exposed
- suggested mitigation if known

## Supported versions

Security support follows [`docs/SUPPORTED-VERSIONS.md`](docs/SUPPORTED-VERSIONS.md).
The current `0.1.x` line is the supported product baseline. Optional adapters
such as Temporal or Langfuse are best-effort integrations and are not bundled as
platform services.

## Security model

Current design and review documents:

- [`docs/security/THREAT-MODEL.md`](docs/security/THREAT-MODEL.md)
- [`docs/security/SECURITY-REVIEW.md`](docs/security/SECURITY-REVIEW.md)
- [`docs/ops/ENTERPRISE-AUTH.md`](docs/ops/ENTERPRISE-AUTH.md)
- [`docs/ops/MULTI-TENANCY.md`](docs/ops/MULTI-TENANCY.md)
- [`docs/ops/AUDIT-CONSISTENCY.md`](docs/ops/AUDIT-CONSISTENCY.md)
- [`docs/AI-PLATFORM.md`](docs/AI-PLATFORM.md)

Important defaults:

- Admin writes are denied unless Resource, Action, Field, and Scope permit them.
- JavaScript can read only the HttpOnly session cookie surface exposed by the
  browser; the browser never receives the server session secret.
- Non-loopback binds require metrics authentication and stronger secret
  configuration.
- Provider and integration secrets can remain in a vault instead of process
  environment variables.
- Agent and MCP tools use the acting principal's permissions and the same
  audit/policy path as other projections.
- Mutation in the AI assistant requires explicit confirmation.

## Deployment baseline

- Serve the Admin UI over HTTPS.
- Set a real `FORGE_PUBLIC_URL`.
- Replace all sample secrets.
- Keep `FORGE_TRUST_FORWARDED=0` until a trusted proxy is verified (the bundled
  compose stack sets `1` only because its nginx overwrites the header).
- Use explicit CORS and WebSocket origin allowlists.
- Keep `/docs` closed on public binds unless intentionally published.
- Use a dedicated least-privilege database role.
- Keep PostgreSQL and Redis private to the deployment network.
- Store provider/integration keys in the vault or a managed secret store.
- Run the supplied security audit before release.
- Back up the database and object store consistently.

## Security-relevant changes

Changes to auth, sessions, authorization, SQL scoping, file upload, outbound HTTP,
MCP, AI tools, migrations, orchestration, or deployment configuration need:

- a threat-model update when the asset or attack path changes
- negative tests for denial and cross-tenant access
- audit and idempotency evidence for mutations
- secret-redaction review for new traces or logs
- `scripts/security-audit` and the relevant CI gates

See [`CONTRIBUTING.md`](CONTRIBUTING.md) for the normal contribution workflow.
