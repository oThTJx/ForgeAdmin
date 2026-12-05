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
| WebAuthn | beta | wired | Profile enroll/revoke; login assertion follows |
| API keys | beta | wired | issue/list/revoke + `forge_` Bearer CompositeAuth |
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
2. WebAuthn: Profile register/revoke via `/auth/mfa/webauthn/*`; login assertion is next.
3. API keys: Profile issue (plaintext once) / revoke; machine clients send
   `Authorization: Bearer forge_<prefix>_<secret>`; CompositeAuth loads `UserAccount`
   for the actor (scopes subset of actor permissions when non-empty).
4. Persistence: system `MigrationContribution` owns `forge_user_mfa` /
   `forge_webauthn_credentials` / `forge_api_keys` / `forge_mfa_pending`.

## Non-goals

- Dual session cookies or a second permission cache
- Pepper sourced from the admin seed password
