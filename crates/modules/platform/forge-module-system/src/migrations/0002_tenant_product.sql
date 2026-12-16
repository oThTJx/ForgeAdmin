ALTER TABLE public.forge_tenants
    ADD COLUMN IF NOT EXISTS product_id text;
