# Release checklist

Deterministic gates before tagging a Forge platform release. Pair with
[`SUPPORTED-VERSIONS.md`](SUPPORTED-VERSIONS.md) and [`UPGRADING.md`](UPGRADING.md).

`v0.1.0` is created only at Plan 0 Final Checkpoint after Tasks 1–11 pass —
not after intermediate docs or gate commits.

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

13. [ ] Changelog entry for user-visible changes under a single pre-tag `Unreleased` section (or the new version section created at tag time).
14. [ ] `docs/UPGRADING.md` updated for any format / MSRV / dependency floor bump.
15. [ ] `docs/SUPPORTED-VERSIONS.md` still matches pins in repo.
16. [ ] `node scripts/check-docs-links.mjs` PASS on the live-doc allowlist.

## Tag

17. [ ] Version bump in `workspace.package.version` / frontend `package.json` as needed.
18. [ ] Annotated git tag `vX.Y.Z` on the release commit.
19. [ ] Publish notes linking threat-model and upgrade sections for the release.
