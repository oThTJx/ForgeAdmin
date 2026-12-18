-- W8-1b: platform analytics projections.
-- Only projected, aggregated columns land here; business rows stay in their
-- tenant tables. Refreshes are idempotent upserts keyed by tenant.
CREATE TABLE IF NOT EXISTS forge_read_model_tenant (
    tenant_id text PRIMARY KEY,
    name text NOT NULL,
    status text NOT NULL,
    members bigint NOT NULL DEFAULT 0,
    updated_at_unix bigint NOT NULL DEFAULT 0
);
