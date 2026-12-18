-- W6 Task 8: API keys can be confined to a tenant-product instance and feature.
ALTER TABLE public.forge_api_keys
    ADD COLUMN tenant_product_id text,
    ADD COLUMN feature text;
