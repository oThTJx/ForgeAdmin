---
audience: developer
status: active
title: Contract evolution (Module / Seam)
---

# Contract evolution (Module / Seam)

Rules for evolving Module and Seam contracts without Capability re-declaration.
Capability contract metadata is Contribution-carried ([ADR-022](ADR/022-contribution-contract-metadata.md));
it is **not** listed on `ModuleDescriptor`.

## Module version

- `ModuleDescriptor.version` is a validated `semver::Version` (default `0.1.0`).
- Invalid version strings fail closed via `ModuleDescriptor::try_version` →
  `ModuleError::InvalidVersion`.
- Prefer aligning descriptor version with the crate `CARGO_PKG_VERSION`.
- Kernel does **not** depend on `forge-contracts`; Capability ownership is derived
  from the ModuleId that registered a `CapabilityContribution`.

## Additive (non-breaking)

- New optional Seam `provides` / `requires` that existing Profiles can ignore.
- New Contribution slot types consumed only by Profiles that opt in.
- New Capability bindings under an existing Module (catalog uniqueness still applies).
- Patch/minor Module version bumps that preserve Seam names and dependency kinds.

## Breaking

- Removing or renaming a Seam that other Modules `requires`.
- Changing a `Required` dependency to drop a provider without a migration path.
- Major Module version bumps that change Seam semantics or identity.
- Requiring Capability metadata on Modules that only ship Router / Job /
  Migration / AdminResource / Provider contributions (compatibility projections
  remain valid without Capability).

## Deprecation

1. Announce in CHANGELOG + this document (Seam name or Module major).
2. Keep the old Seam/provider for at least one minor line; prefer dual-provide.
3. Fail closed in compose preflight when a Profile still requires a removed Seam
   after the deprecation window.
4. Do not re-encode Capability ids onto `ModuleDescriptor` as a migration aid.

## Related

- [PLATFORM-CONTRACTS.md](PLATFORM-CONTRACTS.md) — dependency-layer authority
- [ADR-021](ADR/021-module-bundle-profile.md) — Module / Bundle / Profile / Seam / Contribution
- [ADR-022](ADR/022-contribution-contract-metadata.md) — Contribution-carried Capability
