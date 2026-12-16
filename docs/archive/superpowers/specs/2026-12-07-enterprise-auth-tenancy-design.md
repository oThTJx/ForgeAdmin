> **Historical.** Completed plan/spec. Paths and commands may be stale; current code and live docs win. Authority: `docs/STANDARDS.md`.

# Spec: WebAuthn login MFA + tenant product sample

> **Tenancy naming:** wherever this draft says `FORGE_TENANT_MODE=required|off`,
> read `multi|single` ([ADR-031](../../ADR/031-foundational-multi-tenancy.md)).

**Status:** Accepted design (2026-12-07; post-review fixes)  
**Track:** B — Security & authz  
**Owner:** Auth + Admin host  
**Supersedes:** Platform completeness **Q4** (WebAuthn downgraded to Beta / no login assertion) in  
`docs/superpowers/specs/2026-12-06-platform-completeness-design.md` and matching acceptance in  
`docs/superpowers/plans/2026-12-06-platform-completeness-master.md`  
**Inputs:** `forge-auth` WebAuthn ES256 subset; system MFA routes (register only); `FORGE_TENANT_MODE`; scorecard gap

## 1. Objective

1. **WebAuthn** becomes a real Admin **login MFA factor** (scoped Stable), not enroll-only Beta theater.
2. **Tenant mode** gains a **copyable host sample**: `FORGE_TENANT_MODE=multi`
   (historically named `required` in this draft) with two tenants, proven by
   host IT.

## 2. Amendment (completeness Q4)

| Prior Q4 | This design |
|----------|-------------|
| WebAuthn Beta; enroll/revoke/status only; login never treats WebAuthn as MFA | WebAuthn is an MFA factor via assert begin/finish bound to `pending_token` |
| Rationale: ceremony/e2e cost | Default evidence is **host IT + `WebAuthnTestAuthenticator`**; browser e2e stays optional (`REQUIRE_E2E=1`) |
| Docs/claims forbid “WebAuthn MFA stable” | Claims gate updated; STABILITY marks **scoped Stable** |

Completeness design/master files must gain a top **Superseded-by** pointer to this spec when implementation starts.

## 3. Decisions

| # | Question | Choice |
|---|----------|--------|
| Q1 | MFA factors | User may complete MFA with **any enrolled** factor: WebAuthn, TOTP, or recovery |
| Q1b | When is `recovery` listed? | **Iff** a TOTP account exists with non-empty `recovery_hashes` (WebAuthn-only users do not get `recovery` unless TOTP recovery exists) |
| Q2 | UI default | If `factors` contains `webauthn`, login UI defaults to passkey; else TOTP; recovery remains a toggle when listed |
| Q3 | Crypto scope | Keep existing ES256 / origin-bound RP subset; do **not** expand to full WebAuthn L2 |
| Q4 | Soft enroll | Remains **loopback-only** |
| Q5 | Default CI evidence | Host/unit IT with test authenticator; not Playwright-as-gate |
| Q6 | Tenant depth | Attribute `tenant` + `tenant_id` on orders; **no** schema-per-tenant |
| Q7 | CRM/mall | Stay on `FORGE_TENANT_UNSCOPED_ALLOW` with documented single-tenant risk |
| Q8 | API keys | Remain Beta |

## 4. Non-goals

- Replacing TOTP with WebAuthn-only.
- Discoverable-credential UX overhaul / platform authenticator productization.
- Multi-attestation format matrix.
- Schema/DB-per-tenant, billing tenants, tenant admin UI.
- Backfilling tenant columns onto every sample module.

## 5. Current state (evidence)

**WebAuthn shipped**

- RP + `begin/finish_registration`, `begin/finish_assertion`, `upsert_credential` in `crates/runtime/forge-auth/src/webauthn.rs` (+ tests).
- Host wires `WebAuthnService` + `PgWebAuthnCredStore` in `wiring/enterprise_auth.rs`.
- HTTP: register begin/finish/soft + revoke in `forge-module-system` `routes/mfa.rs`; **no assert routes**.
- Login MFA: TOTP/recovery only (`routes/auth.rs`, `LoginMfaDeps` without WebAuthn).
- UI: `login.tsx` `mfaMode: "totp" | "recovery"` only; Profile enroll/revoke.

**Tenant shipped (historical naming)**

- Then: `FORGE_TENANT_MODE=off|required` + allowlist. Now: `single|multi` (ADR-031);
  `enforce_tenant("tenant_id")` preflight; seed admin `tenant=default`.
- Host IT for two-tenant isolation lives under `FORGE_TENANT_MODE=multi`
  (`apps/forge-admin/server/tests/tenant_required_sample.rs`).

## 6. Target behavior

### 6.1 Login MFA sequence

```mermaid
sequenceDiagram
  participant UI as LoginUI
  participant Auth as AuthRoutes
  participant Pending as MfaPendingStore
  participant WA as WebAuthnService
  participant Creds as PgWebAuthnCredStore

  UI->>Auth: POST /auth/login
  Auth->>Pending: create ticket
  Auth-->>UI: mfa_required + pending_token + factors
  alt webauthn in factors
    UI->>Auth: POST assert/begin {pending_token}
    Auth->>Creds: load user credentials
    Auth->>WA: upsert + begin_assertion
    Auth-->>UI: publicKey options
    UI->>Auth: POST assert/finish {pending_token, credential}
    Auth->>WA: finish_assertion
    Auth->>Creds: persist sign_count
    Auth-->>UI: session cookie
  else totp or recovery
    UI->>Auth: existing mfa challenge
    Auth-->>UI: session cookie
  end
```

### 6.2 API surface

| Method | Path | Notes |
|--------|------|-------|
| POST | `/auth/mfa/webauthn/assert/begin` | Body: `pending_token`; returns WebAuthn assertion options |
| POST | `/auth/mfa/webauthn/assert/finish` | Body: `pending_token` + `challenge_id` + credential response; issues session on success |

`mfa_required` JSON **must** include:

```json
{
  "mfa_required": true,
  "pending_token": "...",
  "factors": ["webauthn", "totp", "recovery"]
}
```

`factors` is computed from stores:

- `webauthn` if `WebAuthnCredStore::list_for_user` returns any non-revoked cred
- `totp` if TOTP is enrolled
- `recovery` iff TOTP account has non-empty `recovery_hashes`

Omit absent factors.

**DI split (locked):**

- `LoginMfaDeps` gains **`SharedWebAuthnCreds` only** (login gate needs list/emptiness).
- Assert begin/finish handlers **Inject** `SharedWebAuthn` + `SharedWebAuthnCreds` + `SharedMfaPending` (+ sessions) separately — do not stuff the WebAuthn service into `LoginMfaDeps` (keeps HandlerFn arity / login path lean).

**Pending store (locked):** `MfaPendingStore` today is consume-only. Add **`peek`** (non-consuming, expiry + optional IP check). Assert **begin** uses `peek`; assert **finish** and TOTP `mfa_challenge` **consume** on success. Finish body **must** include `challenge_id` returned from begin (bound to pending user via in-memory challenge on `WebAuthnService`; reject mismatch).

### 6.3 Frontend

- `login.tsx`: add `webauthn` mode; call assert begin/finish via `authApi`; use `navigator.credentials.get` when available; test authenticator path remains server-side for CI.
- Profile / i18n: remove “Beta / login assertion follows” copy.
- OpenAPI catalog: document assert routes.

### 6.4 Tenant sample

- Seed (behind existing sample/seed flags as appropriate): user `tenant_b_admin` with attr `tenant=tenant-b`; orders rows for `default` and `tenant-b`.
- Host IT: boot with `FORGE_TENANT_MODE=multi` (was `required` in this draft); as tenant A list orders → only A rows; get B id → empty/404; missing tenant attr → fail-closed scope.
- Docs: `MULTI-TENANCY.md` gains “Host sample” section pointing at seed + IT.

### 6.5 Stability & claims

- `docs/STABILITY.md`: WebAuthn → **Stable (scoped)** — Admin login MFA, ES256, origin-bound RP; not full WebAuthn L2.
- `scripts/check-docs-claims.mjs`: remove/replace ban that forbids scoped Stable MFA claims; add ban for “full WebAuthn L2” / “all attestation formats” overclaims; forbid stale “login assertion follows” as if still unfinished after merge.
- `ENTERPRISE-AUTH.md`, `USER-GUIDE.md`, `ROADMAP.md` updated in same track.

## 7. Acceptance

| ID | Criterion |
|----|-----------|
| B1 | Assert begin/finish routes registered; OpenAPI lists them |
| B2 | Login with only WebAuthn enrolled succeeds via assert (IT) |
| B3 | Login with only TOTP still succeeds; recovery still works |
| B4 | `sign_count` increments and counter regression denied |
| B5 | Soft enroll non-loopback still 403 |
| B6 | `factors[]` accurate; UI defaults per Q2 |
| B7 | Host IT: `required` mode cross-tenant isolation on orders |
| B8 | Completeness Q4 marked superseded; STABILITY + claims + ENTERPRISE-AUTH aligned |
| B9 | Default CI green without Playwright |

## 8. Risks

| Risk | Mitigation |
|------|------------|
| Browser WebAuthn flaky in CI | Do not gate on Playwright; use test authenticator |
| Overclaiming “Stable WebAuthn” | Scoped wording + claims ban for L2 |
| Pending token fixation | `peek` on begin; `consume` only on successful finish; finish requires `challenge_id` matching begin |
| Track A moves enterprise_auth mid-B | A plan forbids that phase until B merges |

## 9. Doc impact

- This spec; implementation plan `plans/2026-12-07-enterprise-auth-tenancy.md`
- Live docs: STABILITY, ENTERPRISE-AUTH, MULTI-TENANCY, ROADMAP, USER-GUIDE, FRONTENDS (if login UX noted)
- Claims script + fixtures
- Completeness design/master supersede banners
