> **Historical.** Completed plan/spec. Paths and commands may be stale; current code and live docs win. Authority: `docs/STANDARDS.md`.

﻿# Enterprise Auth (WebAuthn MFA) + Tenancy Sample Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Make WebAuthn a real Admin login MFA factor (scoped Stable) with host IT evidence, and ship a two-tenant `FORGE_TENANT_MODE=multi` host sample (this plan historically said `required`).

**Architecture:** Reuse `forge-auth::webauthn` assertion APIs; extend system MFA routes + login factor detection; bind ceremonies to `pending_token`; update SPA login; flip STABILITY/claims; add tenant seed + host IT. Default CI uses `WebAuthnTestAuthenticator`, not Playwright.

**Tech Stack:** Rust (forge-auth, forge-module-system, forge-admin-server), React login UI, Vitest as needed, existing PG test harness.

**Spec:** `docs/superpowers/specs/2026-12-07-enterprise-auth-tenancy-design.md`

## Global Constraints

- Vocabulary: Module / Bundle / Profile / Seam / Contribution.
- Supersede completeness Q4; do not leave Beta login copy after merge.
- Soft enroll remains loopback-only.
- Crypto stays ES256 origin-bound subset.
- Default CI must pass without `REQUIRE_E2E`.
- Do not commit unless the user explicitly asks.
- Implement **after** Track C docs-dx (avoid claim-edit collisions); **before** Track A enterprise_auth extraction.

## File map

| Path | Role |
|------|------|
| `crates/modules/forge-module-system/src/routes/auth.rs` | Trigger MFA if TOTP **or** WebAuthn; emit accurate `factors` |
| `crates/modules/forge-module-system/src/enterprise_auth/mfa_pending.rs` | Add `peek`; begin uses peek, finish consumes |
| `crates/modules/forge-module-system/src/routes/mfa.rs` | assert begin/finish handlers |
| `crates/modules/forge-module-system/src/routes/mod.rs` | Register assert routes |
| `crates/modules/forge-module-system/src/routes/auth.rs` `LoginMfaDeps` | Add webauthn service + cred store |
| `apps/forge-admin/server/src/wiring/*` | Wire expanded `LoginMfaDeps` |
| `apps/forge-admin/server/src/openapi_catalog.rs` (or shards) | Document assert paths |
| `apps/forge-admin/web/src/pages/login.tsx` | Passkey MFA mode |
| `apps/forge-admin/web/src/admin/shell/auth-api.ts` + `types.ts` | Assert API helpers |
| `apps/forge-admin/server/tests/*` | WebAuthn MFA IT + tenant IT |
| `docs/STABILITY.md`, `ops/ENTERPRISE-AUTH.md`, `ops/MULTI-TENANCY.md`, `ROADMAP.md`, `USER-GUIDE.md` | Status flip |
| `scripts/check-docs-claims.mjs` | Replace WebAuthn ban |
| Completeness design/master | Superseded-by banners |

---

### Task 1: Supersede Q4 banners + claims prep note

**Files:**
- Modify: `docs/superpowers/specs/2026-12-06-platform-completeness-design.md`
- Modify: `docs/superpowers/plans/2026-12-06-platform-completeness-master.md`

- [x] **Step 1: Insert banner at top of both files**

```markdown
> **Superseded (WebAuthn Q4):** Login-assertion deferral is revoked by
> [`2026-12-07-enterprise-auth-tenancy-design.md`](../specs/2026-12-07-enterprise-auth-tenancy-design.md).
> Treat Q4 Beta/no-assert acceptance as historical.
```

(Adjust relative link from plans/ vs specs/.)

- [ ] **Step 2: Commit (optional)**

```bash
git add docs/superpowers/specs/2026-12-06-platform-completeness-design.md \
  docs/superpowers/plans/2026-12-06-platform-completeness-master.md
git commit -m "$(cat <<'EOF'
docs: supersede completeness Q4 WebAuthn Beta deferral

EOF
)"
```

---

### Task 2: Login MFA gate includes WebAuthn + accurate factors

**Files:**
- Modify: `crates/modules/forge-module-system/src/routes/auth.rs`
- Modify: `LoginMfaDeps` (add **`webauthn_creds: SharedWebAuthnCreds` only** — not `SharedWebAuthn`)
- Modify: host wiring that builds `SharedLoginMfa`

- [x] **Step 1: Write failing unit/integration test**

In `crates/modules/forge-module-system` tests (or host test): user with WebAuthn cred only (no TOTP) must receive `mfa_required` with `factors` containing `"webauthn"` and **not** `"totp"` / `"recovery"`.

```rust
#[tokio::test]
async fn login_requires_mfa_when_only_webauthn_enrolled() {
    // arrange: user password ok, totp off, one webauthn cred via list_for_user
    // act: login
    // assert: body.mfa_required == true
    // assert: factors == ["webauthn"] (no totp/recovery)
}
```

- [x] **Step 2: Run test — expect FAIL**

Run: `cargo test -p forge-module-system login_requires_mfa_when_only_webauthn_enrolled -- --nocapture`  
Expected: FAIL (today MFA only when `totp_on`)

- [x] **Step 3: Implement factor detection**

Replace the `if totp_on` gate with:

```rust
let webauthn_on = !mfa
    .webauthn_creds
    .list_for_user(&session.user_id)
    .await
    .map_err(WebError::Internal)?
    .into_iter()
    .any(|c| !c.revoked);
let mut factors = Vec::new();
if webauthn_on {
    factors.push("webauthn".into());
}
if totp_on {
    factors.push("totp".into());
    // recovery iff TOTP account has non-empty recovery_hashes
    if totp_has_recovery_codes(&mfa.totp, &session.user_id).await? {
        factors.push("recovery".into());
    }
}
if factors.is_empty() {
    // no MFA — continue session issue as today
} else {
    // delete premature session; issue_pending_for_login(..., factors)
}
```

Wire **`webauthn_creds` only** through `LoginMfaDeps` + DI. Assert handlers Inject `SharedWebAuthn` separately (Task 3).

- [x] **Step 4: Run test — expect PASS**

Run: same as Step 2  
Expected: PASS

- [ ] **Step 5: Commit (optional)**

```bash
git add crates/modules/forge-module-system apps/forge-admin/server/src/wiring
git commit -m "$(cat <<'EOF'
feat(auth): require MFA when WebAuthn enrolled and emit factors

EOF
)"
```

---

### Task 3: `MfaPendingStore::peek` + assert begin/finish routes

**Files:**
- Modify: `crates/modules/forge-module-system/src/enterprise_auth/mfa_pending.rs` (+ PG impl)
- Modify: `crates/modules/forge-module-system/src/routes/mfa.rs`
- Modify: `crates/modules/forge-module-system/src/routes/mod.rs`
- Modify: OpenAPI catalog entries for assert paths
- Test: pending peek unit test + assert IT with `WebAuthnTestAuthenticator`

- [x] **Step 1: Failing peek test**

```rust
#[tokio::test]
async fn mfa_pending_peek_does_not_consume() {
    let store = MemoryMfaPendingStore::new();
    // save ticket
    let once = store.peek(&token, now, None).await.unwrap();
    assert!(once.is_some());
    let twice = store.peek(&token, now, None).await.unwrap();
    assert!(twice.is_some());
    let consumed = store.consume(&token, now, None).await.unwrap();
    assert!(consumed.is_some());
    assert!(store.peek(&token, now, None).await.unwrap().is_none());
}
```

- [x] **Step 2: Implement `peek` on trait + Memory + Pg** (same expiry/IP rules as consume, no delete).

- [x] **Step 3: Failing assert IT**

```rust
#[tokio::test]
async fn webauthn_assert_finish_issues_session_and_bumps_sign_count() {
    // 1. enroll via soft or register+TestAuthenticator
    // 2. login -> pending_token + factors includes webauthn
    // 3. assert/begin with pending_token (peek)
    // 4. TestAuthenticator.finish_assertion using returned challenge_id
    // 5. assert/finish { pending_token, challenge_id, ... } -> Set-Cookie session
    // 6. reload cred: sign_count increased
}
```

- [x] **Step 4: Implement handlers (locked binding)**

`POST /auth/mfa/webauthn/assert/begin`:

1. **`peek`** pending by `pending_token` (do **not** consume); verify not expired; bind user id.
2. `list_for_user` → `webauthn.upsert_credential` each non-revoked cred.
3. `begin_assertion(user_id)` → JSON includes **`challenge_id`** (client must echo on finish).
4. Inject `SharedWebAuthn` + `SharedWebAuthnCreds` + `SharedMfaPending` on the handler — **not** via `LoginMfaDeps`.

`POST /auth/mfa/webauthn/assert/finish`:

1. Body: `pending_token`, **`challenge_id`**, credential fields.
2. `peek` then verify challenge belongs to pending user; `finish_assertion`.
3. Persist `sign_count` via cred store.
4. **`consume`** pending ticket; create session (same success path as `mfa_challenge`).

Register routes in `routes/mod.rs`.

- [x] **Step 5: Soft-enroll regression (B5)**

```rust
#[tokio::test]
async fn webauthn_soft_enroll_forbidden_off_loopback() {
    // non-loopback peer -> 403 on register/soft
}
```

Keep existing behavior; add/ensure test stays green.

- [x] **Step 6: OpenAPI** — document assert begin/finish next to register paths.

- [x] **Step 7: Run tests — expect PASS**

```powershell
cargo test -p forge-module-system mfa_pending_peek
cargo test -p forge-module-system webauthn_assert
cargo test -p forge-auth --test webauthn
```

- [ ] **Step 8: Commit (optional)**

```bash
git commit -m "$(cat <<'EOF'
feat(auth): peek MFA pending and add WebAuthn login assertion routes

EOF
)"
```

---

### Task 4: Frontend login passkey MFA

**Files:**
- Modify: `apps/forge-admin/web/src/admin/shell/types.ts` (`LoginResponse.factors`, assert types)
- Modify: `apps/forge-admin/web/src/admin/shell/auth-api.ts`
- Modify: `apps/forge-admin/web/src/pages/login.tsx`
- Modify: i18n `zh-CN` / `en-US` auth strings; Profile Beta copy

- [x] **Step 1: Extend auth API**

```ts
webauthnAssertBegin: (pending_token: string) =>
  client.post<WebAuthnAssertOptions>("/auth/mfa/webauthn/assert/begin", { pending_token }),
webauthnAssertFinish: (body: WebAuthnAssertFinish) =>
  client.post<LoginResponse>("/auth/mfa/webauthn/assert/finish", body),
// WebAuthnAssertFinish includes challenge_id from begin
```

- [x] **Step 2: Login UI**

- Parse `factors` from `mfa_required` response.
- Default `mfaMode` to `"webauthn"` when included, else `"totp"`.
- On passkey verify: begin → keep `challenge_id` → `navigator.credentials.get` (feature-detect) → finish with `challenge_id`; on missing WebAuthn API show error + offer TOTP if available.
- Show recovery toggle **only** when `factors` includes `"recovery"`.

- [x] **Step 3: Remove Beta copy** from Profile / USER-facing i18n keys mentioning “Beta” / “assertion follows”.

- [x] **Step 4: Frontend checks**

```powershell
pnpm -C apps/forge-admin/web typecheck
pnpm -C apps/forge-admin/web test
pnpm -C apps/forge-admin/web lint
```

Expected: PASS

- [ ] **Step 5: Commit (optional)**

```bash
git commit -m "$(cat <<'EOF'
feat(web): support WebAuthn passkey on Admin login MFA challenge

EOF
)"
```

---

### Task 5: STABILITY + ENTERPRISE-AUTH + claims flip

**Files:**
- Modify: `docs/STABILITY.md`
- Modify: `docs/ops/ENTERPRISE-AUTH.md`
- Modify: `docs/ROADMAP.md`
- Modify: `docs/USER-GUIDE.md`
- Modify: `scripts/check-docs-claims.mjs`
- Modify/create fixtures under `scripts/check-docs-claims.fixtures/`

- [x] **Step 1: STABILITY row**

WebAuthn / invitations split if needed:

```markdown
| WebAuthn (Admin login MFA, ES256, origin-bound) | **Stable (scoped)** | Not full WebAuthn L2 |
| Invitations | **Beta** | … |
```

- [x] **Step 2: Replace claims ban**

Remove/replace:

```js
/WebAuthn\s+MFA\s+is\s+(production[- ]ready|stable|complete)/i
```

With bans that still catch overclaims:

```js
{
  re: /full\s+WebAuthn\s+L2/i,
  reason: "Platform ships scoped ES256 Admin MFA, not full WebAuthn L2",
},
{
  re: /login\s+assertion\s+follows/i,
  reason: "Login assertion shipped — remove stale deferral copy",
},
```

Allow scoped phrasing used in STABILITY/ENTERPRISE-AUTH.

- [x] **Step 3: Run** `node scripts/check-docs-claims.mjs` — fix any live hits.

- [ ] **Step 4: Commit (optional)**

```bash
git commit -m "$(cat <<'EOF'
docs: mark scoped WebAuthn login MFA stable and update claims gate

EOF
)"
```

---

### Task 6: Tenant host sample + IT

**Files:**
- Modify: seed path (`apps/forge-admin/server/src/wiring/seeds.rs` or system seed)
- Create/modify: `apps/forge-admin/server/tests/tenant_required_sample.rs` (name flexible)
- Modify: `docs/ops/MULTI-TENANCY.md`

- [x] **Step 1: Failing host IT**

```rust
#[tokio::test]
#[ignore = "requires FORGE_DATABASE_URL"] // or follow existing PG IT pattern
async fn tenant_required_isolates_orders_across_two_tenants() {
    // boot/policy with FORGE_TENANT_MODE=multi
    // identity tenant=default lists only default orders
    // get other tenant order id -> not found / empty
}
```

- [x] **Step 2: Seed second tenant user + orders** (respect `FORGE_SEED_SAMPLES` if that is the existing knob; document the env in MULTI-TENANCY).

- [x] **Step 3: Implement until IT passes under PG CI pattern (`REQUIRE_PG` / `ci-pg.sh`).

- [x] **Step 4: MULTI-TENANCY “Host sample” section** with env + expected IT command.

- [ ] **Step 5: Commit (optional)**

```bash
git commit -m "$(cat <<'EOF'
feat: add two-tenant host sample and required-mode isolation test

EOF
)"
```

---

## Spec coverage

| Spec ID | Task |
|---------|------|
| B1–B4 | Tasks 2–3 |
| B5 | Task 3 Step 5 |
| B6 | Task 4 |
| B7 | Task 6 |
| B8 | Tasks 1 + 5 |
| B9 | Global Constraints + Task 3 IT |

## Execution handoff

Next: Track A thinning (`2026-12-07-host-system-thinning.md`), Phase enterprise_auth only after this merges.
