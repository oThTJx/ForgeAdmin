---
audience: developer
status: active
title: Bundles
---

# Bundles

TOML-only composition slices. Profiles under `apps/*/profile.toml` list bundle
names; `forge-compose` applies them in order with replace-by-id semantics.

| File | Purpose |
|------|---------|
| `base.bundle.toml` | system + settings + task + storage + messaging + integrations |
| `admin.bundle.toml` | crm + member + ai + payment (default Admin product; sample rows need `FORGE_SEED_SAMPLES=1`) |
| `commerce.bundle.toml` | distribution + mall + CMS (loaded by the default Admin profile) |
| `payments.bundle.toml` | payment Module only, for Profiles that supply the required host slots |
| `api-minimal.bundle.toml` | health (minimal API proof) |
| `worker.bundle.toml` | worker (jobs-only proof) |
| `case-analysis.bundle.toml` | optional **Proof** durable-run tracer (needs host feature `module-case-analysis`; not a product surface) |

`forge.module.distribution` / `mall` / `cms` are **product** modules (provider /
router / page / persistence / authz). The default Admin profile loads them
through the `commerce` bundle; their Cargo features (`module-distribution` /
`module-mall` / `module-cms`) are part of the `forge-admin-server` default
feature set. Other profiles that want them must still add both the feature and
a Bundle row; UI enters `registry.ts` only when the exported schema includes
their `component_key` (`scripts/check-strip-matrix.ps1`). `case-analysis` remains
Proof-only.

Do not put Rust business code here.
