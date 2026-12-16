---
audience: maintainer
status: active
title: Release checklist
---

# Release checklist

Deterministic gates before tagging a Forge platform release. Pair with
[`SUPPORTED-VERSIONS.md`](SUPPORTED-VERSIONS.md) and [`UPGRADING.md`](UPGRADING.md).

Target tag for the platform-completeness master plan: **`v0.2.0`**. Do not tag
until the Preflight and Contract sections below are green on a release commit.
Workspace / frontend package versions remain `0.1.0` until that tag commit bumps
them together.

## Preflight

1. [ ] `scripts/check-supported-versions` PASS (Rust MSRV, Node/pnpm, Postgres/Redis pins).
2. [ ] `scripts/security-audit` PASS (threat model, deny/audit when installed, non-root image). Soft-skip is forbidden.
3. [ ] `scripts/ci.sh` (or equivalent provider) PASS on the release commit — includes docs-link, registry matrix, standards, and schema drift.
4. [ ] `scripts/smoke-examples` and `scripts/smoke-admin-platform` PASS.

## Contract immutability

5. [ ] **Migration immutability** — `cargo test -p forge-data --test migration_checksum` (and host ledger apply path) reject edited applied SQL; do **not** treat CLI demo `forge migrate check` (sample migrations only) as release evidence.
6. [ ] **Admin schema checksum** — `apps/forge-admin/web/src/spec/admin-schema.json` matches
   `export-admin-schema` output (CI drift gate).
7. [ ] **Agent run compatibility** — `cargo test -p forge-contracts --test upgrade_formats`.
8. [ ] **Compose / profiles** — `cargo test -p forge-compose`;
   `forge-admin --profile apps/api-minimal/profile.toml --check-profile` and
   `forge-admin --profile apps/worker/profile.toml --role worker --check-profile`.

## Security & supply chain

9. [ ] Security gates green (`cargo deny` / `cargo audit` on release runners).
10. [ ] No secret material in tree (`security-audit` secret scan).
11. [ ] Container runs as non-root (`USER forge`).
12. [ ] **Signed artifacts** — release tarballs / container images signed with the
    project signing key (cosign or equivalent); record digest in the release notes.

## Docs

13. [x] Changelog entry for user-visible changes under a single pre-tag `Unreleased` section (or the new version section created at tag time).
14. [x] `docs/UPGRADING.md` updated for readiness checks / worker probe / metrics.
15. [x] `docs/SUPPORTED-VERSIONS.md` still matches pins in repo (Rust 1.98, Node 20/22, pnpm 11.22, PG 15/16).
16. [x] Live-doc allowlist includes ops runbooks/dashboards; `node scripts/check-docs-links.mjs` expected PASS before tag.
17. [x] Operator surfaces documented: [ops/RUNBOOKS.md](ops/RUNBOOKS.md),
    [ops/DASHBOARDS.md](ops/DASHBOARDS.md), [ops/BACKUP.md](ops/BACKUP.md);
    `/ready` checks + `FORGE_WORKER_PROBE_PATH` called out in STANDARDS / CONFIGURATION / GETTING-STARTED / TROUBLESHOOTING.

## Tag

18. [ ] Version bump in `workspace.package.version` / frontend `package.json` to `0.2.0`.
19. [ ] Annotated git tag `v0.2.0` on the release commit (only after Preflight + Contract green).
20. [ ] Publish notes linking threat-model and upgrade sections for the release.
