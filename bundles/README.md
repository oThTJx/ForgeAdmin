# Bundles

TOML-only composition slices. Profiles under `apps/*/profile.toml` list bundle
names; `forge-compose` applies them in order with replace-by-id semantics.

| File | Purpose |
|------|---------|
| `base.bundle.toml` | system + task + storage |
| `admin.bundle.toml` | orders + crm (Admin profile) |
| `api-minimal.bundle.toml` | system only |
| `worker.bundle.toml` | task only |

Do not put Rust business code here.
