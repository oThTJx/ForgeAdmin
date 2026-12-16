# ADR-029: Member-authenticated route class

Status: Accepted
Date: 2026-12-11
**Depends on:** ADR-021, ADR-025
**Related:** C-end message center design (historical, non-normative:
[`archive design`](../archive/superpowers/specs/2026-12-10-cend-message-center-design.md))

## Context

Forge hosts today expose two HTTP contribution families:

- `public_routes` — no session middleware
- `protected_routes` — admin `auth_session_required` (Bearer **or** `forge_session` cookie)

Member/C-end APIs (`/member/...`) lived on `public_routes` and re-parsed Bearer tokens inside each handler. That is easy to miss, diverges on error shapes, and cannot share a single fail-closed mount point with rate limits and OpenAPI catalog checks.

A generic `scoped_routes{kind}` bag was considered and rejected: kinds would proliferate without a host mounting story, and Contribution merge would lose the “fixed typed aggregate” property from ADR-021/025.

## Decision

1. **Third contribution family:** `MemberRouterContribution` / `ModuleContributions.member_routes`.
2. **Principal:** `forge_auth::MemberPrincipal { member_id, test_only }` injected only by middleware; `FromRequestParts` reads **extensions only**.
3. **Credential:** `Authorization: Bearer` only. Cookie credentials are ignored so admin session cookies cannot open C-end surfaces.
4. **Failure shape:** missing/invalid/resolver errors → **401 with empty body** (no token-shape oracle).
5. **Host mount:** independent Axum tree with `member_session_required` and a **separate** rate-limit instance (not the public limiter).
6. **Catalog:** `member_routes.catalog` merges into the host total catalog before `build_checked`.
7. **Validate:** normalize `{param}` → `{}`, then reject non-empty pairwise intersections of public / protected / member route keys (`METHOD` + normalized path).

## Consequences

- Modules that need authenticated member APIs contribute `member_routes` instead of hand-rolled Bearer parsing on public routes.
- Existing `aud:customer` / assistant customer HTTP can later implement `MemberSessionResolver` (or a dedicated resolver) and move onto this family without a fourth Contribution noun.
- Payment and other C-end bridges keep rejecting `test_only` using the principal field; middleware must propagate it.
- Admin cookie sessions remain orthogonal; operators do not accidentally inherit member privileges via the same cookie jar.

## Non-goals

- Mapping member accounts to operator users
- C-end WebSocket auth
- Migrating every `/member/*` route in this ADR (see implementation plan Task 4+)
