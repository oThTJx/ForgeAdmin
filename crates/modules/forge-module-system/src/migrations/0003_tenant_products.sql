-- contract: forge_tenants.product_id is replaced by forge_tenant_products (pre-release)
CREATE TABLE IF NOT EXISTS public.forge_tenant_products (
    tenant_id text NOT NULL,
    product_id text NOT NULL,
    assigned_at bigint NOT NULL DEFAULT 0,
    CONSTRAINT forge_tenant_products_pkey PRIMARY KEY (tenant_id, product_id),
    CONSTRAINT forge_tenant_products_tenant_nonempty CHECK (tenant_id <> ''),
    CONSTRAINT forge_tenant_products_product_nonempty CHECK (product_id <> '')
);
CREATE INDEX IF NOT EXISTS forge_tenant_products_tenant_idx
    ON public.forge_tenant_products (tenant_id);

INSERT INTO public.forge_tenant_products (tenant_id, product_id, assigned_at)
SELECT id, product_id, 0
FROM public.forge_tenants
WHERE product_id IS NOT NULL AND product_id <> ''
ON CONFLICT DO NOTHING;

ALTER TABLE public.forge_tenants DROP COLUMN IF EXISTS product_id;
