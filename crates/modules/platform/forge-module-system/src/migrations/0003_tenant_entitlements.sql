-- W7-2: authoritative feature/quota snapshot per tenant-product instance.
CREATE TABLE public.forge_tenant_entitlements (
    tenant_product_id text NOT NULL,
    features jsonb DEFAULT '[]'::jsonb NOT NULL,
    quotas jsonb DEFAULT '{}'::jsonb NOT NULL,
    trial_ends_at_unix bigint,
    status text DEFAULT 'active'::text NOT NULL,
    updated_at_unix bigint DEFAULT 0 NOT NULL,
    CONSTRAINT forge_tenant_entitlements_pkey PRIMARY KEY (tenant_product_id),
    CONSTRAINT forge_tenant_entitlements_status_check CHECK (
        status = ANY (ARRAY['active'::text, 'trial'::text, 'suspended'::text, 'expired'::text])
    )
);
