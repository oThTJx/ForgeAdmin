---
audience: developer
status: active
title: Contributing to Forge
---

# Contributing to Forge

Forge is developed with AI assistance and human accountability. A contribution is
welcome when its behavior is conventional, testable, and aligned with the
repository's architecture. Generated volume is not evidence of quality.

## Read first

| Audience | Read |
|----------|------|
| New developer | [`docs/GETTING-STARTED.md`](docs/GETTING-STARTED.md) |
| AI-assisted contributor | [`docs/AI-COLLABORATION.md`](docs/AI-COLLABORATION.md) |
| Module or product change | [`docs/STANDARDS.md`](docs/STANDARDS.md), [`docs/AUTHORING.md`](docs/AUTHORING.md), [`docs/MODULE-AUTHORING.md`](docs/MODULE-AUTHORING.md) |
| Architecture change | [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md), [`docs/PLATFORM-CONTRACTS.md`](docs/PLATFORM-CONTRACTS.md), [`docs/ADR/021-module-bundle-profile.md`](docs/ADR/021-module-bundle-profile.md), [`docs/ADR/022-contribution-contract-metadata.md`](docs/ADR/022-contribution-contract-metadata.md) |
| Frontend change | [`docs/FRONTENDS.md`](docs/FRONTENDS.md) |
| AI product behavior | [`docs/AI-PLATFORM.md`](docs/AI-PLATFORM.md) |
| Tests | [`docs/TESTING.md`](docs/TESTING.md) |

`docs/archive/` is historical context. `docs/superpowers/` holds active plans and
specs; completed ones move to `docs/archive/superpowers/`. Use current source,
live docs, and passing gates as the authority.

## Contribution workflow

1. Define the intended outcome and the smallest affected surface.
2. Identify the change shape: CRUD, command, job, event, adapter, projection, or
   documentation.
3. Find the nearest working example and its tests.
4. Implement through typed Contributions and the single host assembly path.
5. Add focused evidence, then run the relevant repository gates.
6. Update the documentation impact matrix.
7. Submit a focused pull request with reproducible verification.

For cross-layer work, include a short plan before editing. For a bug fix,
reproduce the failure and state the root cause before changing behavior.

## What belongs where

- Framework: `crates/`
- First-class Modules: `crates/modules/<kind>/forge-module-*`
- Bundle TOML: `bundles/`
- Profile host: `apps/forge-admin`
- Non-Admin profile declarations: `apps/api-minimal` and `apps/worker`
- Product frontend: `apps/forge-admin/web`
- Live documentation: `docs/`
- Historical research: `docs/archive/`

Do not add parallel Extension/plugin/capability trees, root admin packages, or a
second product SPA.

## AI-assisted contributions

AI is allowed for design exploration, implementation, tests, review, and
documentation. The human author remains responsible for:

- understanding the change
- verifying every claimed result
- reviewing generated code for security and architecture drift
- preserving user-owned worktree changes
- disclosing unresolved risks and unrun checks

Useful AI output includes exact file references, tests, commands, and measured
evidence. Avoid submitting unreviewed generated fixtures, fabricated command
results, or architectural claims unsupported by the current source.

## Pull request expectations

A pull request should state:

- user-visible or architectural outcome
- scope and explicit non-goals
- source-of-truth docs followed
- commands and results
- skipped/unavailable verification
- migration, security, compatibility, and rollback impact
- documentation updated

Keep commits and review scope coherent. Do not mix unrelated formatting, cleanup,
or generated lockfile churn into a behavior change.

## Verification

Use [`docs/TESTING.md`](docs/TESTING.md) to choose the smallest sufficient set.
Structural changes normally require:

```powershell
powershell -File scripts/check-standards.ps1
powershell -File scripts/check-dep-edges.ps1
node scripts/check-docs-links.mjs
```

Frontend changes also require:

```powershell
pnpm lint
pnpm typecheck
pnpm test
pnpm build
node scripts/check-admin-frontends.mjs
```

Do not weaken a gate solely to accept a generated change.

## Secrets and data

Never commit real passwords, provider keys, vault contents, session cookies,
customer records, or production dumps. Use placeholders and disposable local
fixtures. If a secret is committed accidentally, rotate it and report the
incident privately; deleting it from the latest commit is not sufficient.

## Security issues

Follow [`SECURITY.md`](SECURITY.md). Do not open a public issue containing an
exploitable vulnerability or secret.
