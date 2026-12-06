## Outcome

Describe the user-visible, architectural, or operational outcome.

## Scope

- In scope:
- Out of scope:
- Change shape: CRUD / Command / Job / Event / Adapter / Projection / Docs

## Architecture and security

- [ ] Follows `docs/STANDARDS.md` and the current ADRs.
- [ ] Uses typed Contributions and the single host DI graph.
- [ ] Authorization, tenant scope, field scope, audit, and idempotency were
      reviewed where applicable.
- [ ] No secrets, real customer data, or unredacted credentials are included.
- [ ] Migration changes are append-only and checksum-safe.

## Verification

List exact commands and results.

```text
command → result
```

List verification that was skipped or unavailable, and why.

## Documentation

- [ ] Documentation impact was reviewed.
- [ ] New environment variables, profile keys, or features are documented.
- [ ] Stable API or format changes include stability/upgrading/changelog updates.

## AI assistance

- [ ] AI-assisted work was reviewed by the human author.
- [ ] Generated claims and test results were verified against actual output.
- [ ] Unresolved risks or follow-ups are stated below.

## Risks, rollout, and rollback

Describe migration order, feature flags, deployment notes, observability, and
rollback steps.
