# Release checklist

Deterministic gates before tagging a Forge platform release. Pair with
[`SUPPORTED-VERSIONS.md`](SUPPORTED-VERSIONS.md) and [`UPGRADING.md`](UPGRADING.md).

## Preflight

1. [ ] `scripts/check-supported-versions` PASS (Rust MSRV, Node/pnpm, Postgres/Redis pins).
2. [ ] `scripts/security-audit` PASS (threat model, deny/audit when installed, non-root image).
3. [ ] `scripts/ci.sh` (or equivalent provider) PASS on the release commit.
4. [ ] `scripts/smoke-examples` and `scripts/smoke-admin-platform` PASS.

## Contract immutability

5. [ ] **Migration immutability** — `forge migrate check` / applied checksum suites reject edited history.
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

13. [ ] Changelog entry for user-visible changes.
14. [ ] `docs/UPGRADING.md` updated for any format / MSRV / dependency floor bump.
15. [ ] `docs/SUPPORTED-VERSIONS.md` still matches pins in repo.

## Tag

16. [ ] Version bump in `workspace.package.version` / frontend `package.json` as needed.
17. [ ] Annotated git tag `vX.Y.Z` on the release commit.
18. [ ] Publish notes linking threat-model and upgrade sections for the release.
