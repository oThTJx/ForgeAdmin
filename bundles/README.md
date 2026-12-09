# Bundles

TOML-only composition slices. Profiles under `apps/*/profile.toml` list bundle
names; `forge-compose` applies them in order with replace-by-id semantics.

| File | Purpose |
|------|---------|
| `base.bundle.toml` | system + task + storage |
| `admin.bundle.toml` | orders + crm + member + payment + AI (default Admin product; sample rows need `FORGE_SEED_SAMPLES=1`) |
| `payments.bundle.toml` | payment Module only, for Profiles that supply the required host slots |
| `api-minimal.bundle.toml` | health (minimal API proof) |
| `worker.bundle.toml` | worker (jobs-only proof) |
| `case-analysis.bundle.toml` | optional **Proof** durable-run tracer (needs host feature `module-case-analysis`; not product CCC) |

**Not** in default Admin bundles: `forge.module.distribution` / `mall` /
`affiliate`. Those are optional **product** modules (provider / router / page /
persistence / authz). Enable with host features `module-distribution` /
`module-mall` / `module-affiliate` plus a Profile that lists them; UI enters
`registry.tsx` only when the exported schema includes their `component_key`
(`scripts/check-strip-matrix.ps1`). `case-analysis` remains Proof-only.

Do not put Rust business code here.
