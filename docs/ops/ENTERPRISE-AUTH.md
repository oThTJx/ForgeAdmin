---
audience: operator
status: active
title: Enterprise auth surfaces
---

# Enterprise auth surfaces

Discoverability endpoint: `GET /admin/security/status` (session required).
Profile → Security card shows the same grades. Stability grades follow
[`docs/STABILITY.md`](../STABILITY.md).

## Matrix

| Surface | Grade | Admin UX | Code |
|---------|-------|----------|------|
| Session (HttpOnly + `perm_version`) | stable | wired | `forge-auth` gateway / cookie |
| Login captcha | stable | wired | system auth routes |
| Change password | stable | wired | Profile + `/auth/change-password` |
| TOTP MFA | beta | wired | enroll/confirm/disable + `/auth/mfa/challenge` |
| WebAuthn | stable (scoped) | wired | Admin login MFA assert begin/finish + Profile list/revoke; loopback soft enroll; ES256 origin-bound (not full L2) |
| API keys | beta | wired | scopes or `inherit_permissions` + optional TTL; `forge_` Bearer CompositeAuth |
| OIDC | stable | adapter | `forge-auth-oidc` |
| SAML | experimental | adapter | `forge-auth-saml` |

## Host env

| Var | Role |
|-----|------|
| `FORGE_MFA_PEPPER` | AES key material for TOTP secrets + recovery hashes (required off loopback) |
| `FORGE_API_KEY_PEPPER` | HMAC pepper for API key secrets (required off loopback) |
| `FORGE_WEBAUTHN_RP_ID` | WebAuthn RP id (default: host of origin) |
| `FORGE_WEBAUTHN_ORIGIN` | Expected origin (default: `FORGE_PUBLIC_URL` or `http://127.0.0.1:5180`) |

Peppers are **never** derived from `FORGE_ADMIN_PASSWORD`. Loopback-only ephemeral
peppers are logged as a warn when unset.

## Product path

1. TOTP: Profile enroll → confirm → login returns `mfa_required` + `pending_token` →
   `POST /auth/mfa/challenge` issues the session cookie.
2. WebAuthn: login with an enrolled passkey returns `mfa_required` +
   `factors` including `webauthn` → `POST /auth/mfa/webauthn/assert/begin` then
   `…/assert/finish` (echo `challenge_id`) issues the session cookie. Profile
   lists/revokes credentials; loopback soft enroll via
   `POST /auth/mfa/webauthn/register/soft`. Live registration uses begin/finish.
3. API keys: Profile issue requires explicit scopes **or** `inherit_permissions=true`
   (full actor permissions, warned). Prefer a TTL (`expires_at`). Plaintext shown
   once; revoke from Profile. Machine clients send
   `Authorization: Bearer forge_<prefix>_<secret>`; empty stored scopes inherit
   the actor's current permissions at auth time. Each scope must be a valid
   pattern (`a.b`, `a.*`, `*`), held by the target account, and covered by the
   issuer's own grants; issuing for another actor also needs
   `system.apikey.manage` plus coverage of that actor's whole permission set —
   otherwise the request fails with `403 api_key_scope_escalation`.
4. Persistence: system `MigrationContribution` owns `forge_user_mfa` /
   `forge_webauthn_credentials` / `forge_api_keys` / `forge_mfa_pending`.

## Non-goals

- Dual session cookies or a second permission cache
- Pepper sourced from the admin seed password
