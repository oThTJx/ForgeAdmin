# Security review checklist

Use before releases and when changing authz, Modules, storage, or deploy
config. Pair with [`THREAT-MODEL.md`](THREAT-MODEL.md) and
`scripts/security-audit.sh`.

## Automated gates

- [ ] `bash scripts/security-audit.sh` / `scripts/security-audit.ps1` passes (tools required; no soft-skip).
- [ ] `cargo deny check` (licenses + bans + sources) is clean.
- [ ] `cargo audit` has no unfixed critical/high advisories (waivers in `deny.toml` + `.cargo/audit.toml`).
- [ ] Secret scanning finds no committed credentials.
- [ ] Container image runs as non-root (`USER forge` in `deploy/Dockerfile.api`).
- [ ] SPA nginx emits baseline security headers.
- [ ] Production CORS is explicit (no `*` with credentials).

## Manual review

- [ ] Session invalidation paths covered by tests (`forge-auth` session suites).
- [ ] CSRF posture reviewed for any new cookie-auth surface.
- [ ] Row scope + field masking verified on new Admin resources.
- [ ] Outbound URL policy reviewed for new egress clients.
- [ ] Upload MIME/size limits match product requirements.
- [ ] Module / Profile boundaries remain fail-closed and non-Admin Profiles retain dependency isolation.
- [ ] Agent/tool traces redact secrets.
- [ ] Job leases cannot double-fire for unique keys.
- [ ] Migration checksum gate still enforced in CI / `forge migrate check`.
