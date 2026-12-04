# Comprehensive Review Remediation

**Date:** 2026-12-04

## Goal

Bring the repository in line with the accepted Module / Bundle / Profile
standards and close the highest-impact gaps found by the project review:

- cross-platform release gates;
- a single public vocabulary;
- accurate Dashboard analytics;
- usable typed list filters and saved views;
- first-class non-Admin profile modules;
- accessible Admin entry and a durable product/design contract.

## Global Constraints

- Public vocabulary is limited to Module, Bundle, Profile, Seam, and
  Contribution.
- First-class Modules live under `crates/modules/forge-module-*` with Cargo
  package name equal to the directory and Module id `forge.module.*`.
- Profile hosts under `apps/*` assemble Modules and do not own descriptor maps
  or business Module implementations.
- Profile enablement without a compiled Cargo feature fails closed.
- Admin HTTP uses one sealed DI graph and typed Contributions.
- Every behavioral change follows RED → GREEN → REFACTOR.
- Generated Admin schema bytes must hash identically under LF and CRLF.
- All existing security behavior remains fail closed.

## Acceptance

1. `pnpm --filter forge-admin-web test` passes on Windows with
   `core.autocrlf=true`.
2. No tracked public `Extension` protocol or user-facing plugin/slug vocabulary
   remains outside historical compatibility documentation.
3. `/admin/dashboard` returns complete 7-day login aggregates, role
   distribution, and recent logins without client-side detail caps.
4. CRUD list pages expose declared filterable fields, persist filters in named
   views, and send nested Refine filters to the backend.
5. `api-minimal` and `worker` use real first-class Modules from
   `crates/modules/`.
6. Login meets WCAG AA contrast for normal text, has visible keyboard focus,
   and no longer uses the old plugin copy or purple/glow visual language.
7. `PRODUCT.md` and `DESIGN.md` describe the current product and design system.
8. `cargo fmt`, `cargo clippy`, Rust tests, frontend lint/typecheck/test/build,
   standards, dependency edges, Admin frontend, and security gates pass in the
   current workspace.

## Non-Goals

- Reintroducing dynamic or remote Extension infrastructure.
- Adding a second Admin frontend.
- Building a visual low-code data-model studio.
- Replacing Postgres, Temporal, or OTel with in-process equivalents.

