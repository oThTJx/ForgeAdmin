# W6 — Control-plane hardening (reconstructed plan)

> **Reconstruction note.** The original file was damaged by an earlier
> GBK/UTF-8 encoding accident (the bytes are no longer reversible), which made
> its task list unreadable and its checkboxes unusable. This document restates
> the same scope in clean UTF-8 so the plan can be reviewed and audited. Status
> is evidence-based: every item below points at the tests or code that carry it.

**Goal:** harden the admin control plane before the W7/W8 tenant work: host and
IP policy, MFA gating, impersonation, four-eyes approvals, API-key binding, and
the security test matrix that proves them.

**Constraints**

- No cookie without `Domain`/`Secure`/`HttpOnly` compatibility handling.
- MFA is enforced on control-plane writes, not on reads or tenant surfaces.
- Impersonation never creates a second password path; it swaps the session.
- Approvals are four-eyes: the requester can never approve their own request.
- API keys are bound to an actor and only ever shrink that actor's grants.

## Tasks and status

- [x] **W6-1 Host/IP policy** — `Host` allow-list and forwarded-for trust;
      `forge-web-axum` host tests, IP extraction tests.
- [x] **W6-2 Secure cookie compatibility** — session cookie keeps `Secure`,
      `HttpOnly`, `SameSite`, and an explicit domain when configured;
      `auth_session_middleware` tests.
- [x] **W6-3 MFA gate on control writes** — `control_write_denied_by_mfa`
      rejects unverified control sessions on non-GET methods, allowing
      super-admin/tenant paths per policy. Tests: middleware suite + MFA
      persistence on a real Postgres database.
- [x] **W6-4 Impersonation** — start/end endpoints, session swap,
      `read_only` mode, platform-admin-only start, audit rows; handler tests
      plus the admin web banner model.
- [x] **W6-5 Four-eyes approvals** — `forge-admin-runtime::approvals` with an
      `install_required` seam; self-approval rejected, expiry and state
      transitions covered.
- [x] **W6-6 API-key binding** — keys bind to an actor, scopes are intersected
      with the actor's materialized grants (`api_key_permissions`), and a key
      can never widen them; middleware caps the resolved permissions by the
      session snapshot.
- [x] **W6-7 Security matrix + freeze** — host/IP, MFA, impersonation,
      approvals, API-key suites; `check-standards`, `check-dep-edges`,
      `check-admin-frontends`, docs gates, `check-migrations`, and the
      standalone `scripts/check-baseline-frozen.mjs` gate are wired into CI.

## Evidence

- `forge-admin-server --lib` (host/IP, MFA, impersonation, approvals, keys)
- `forge-auth` middleware + `pg_auth_store` (real Postgres)
- `scripts/check-baseline-frozen.mjs` + its contract test
- Ledger: `.superpowers/sdd/tenant-product-scoping-fixes/progress.md`

## Residual risks

- MFA policy lives in configuration; a deployment that disables it weakens the
  gate without a test failure (documented in `docs/CONFIGURATION.md`).
- The impersonation banner is client-side; a hostile client can hide it, so the
  audit row — not the banner — is the authoritative record.