-- W8-1b: the product half of the platform read model. `PROJECTION_TABLES`
-- already promised `forge_read_model_product`; this migration creates it.
CREATE TABLE IF NOT EXISTS forge_read_model_product (
    id text PRIMARY KEY,
    tenant_id text NOT NULL,
    product_id text NOT NULL,
    status text NOT NULL,
    updated_at_unix bigint NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS forge_read_model_product_tenant_idx
    ON forge_read_model_product (tenant_id);
