# Bundles

TOML-only composition slices. Profiles under `apps/*/profile.toml` list bundle
names; `forge-compose` applies them in order with replace-by-id semantics.

| File | Purpose |
|------|---------|
| `base.bundle.toml` | system + task + storage |
| `admin.bundle.toml` | orders + crm (default Admin product) |
| `api-minimal.bundle.toml` | health (minimal API proof) |
| `worker.bundle.toml` | worker (jobs-only proof) |
| `case-analysis.bundle.toml` | optional durable-run tracer module (needs host feature `module-case-analysis`) |

**Not** in default Admin bundles: `forge.module.distribution` / `mall` /
`affiliate`. Those are ecosystem **proof** modules (Capability / hook /
in-memory flow). Enable with host features `module-distribution` /
`module-mall` / `module-affiliate` plus a Profile that lists them; UI enters
`registry.tsx` only when the exported schema includes their `component_key`
(`scripts/check-strip-matrix.ps1`).

Do not put Rust business code here.
