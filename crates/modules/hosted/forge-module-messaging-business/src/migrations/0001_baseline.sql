CREATE TABLE public.forge_messaging_business_config (
    id text NOT NULL,
    data_scope text NOT NULL,
    tenant_id text,
    tenant_product_id text,
    kind text NOT NULL,
    provider_key text NOT NULL,
    enabled boolean DEFAULT false NOT NULL,
    config_json jsonb DEFAULT '{}'::jsonb NOT NULL,
    secret_ciphertext bytea,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    updated_at timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT forge_messaging_business_config_scope_check CHECK ((data_scope = ANY (ARRAY['deployment'::text, 'tenant'::text, 'tenant_product'::text]))),
    CONSTRAINT forge_messaging_business_config_scope_tenant_check CHECK (
        (data_scope = 'deployment'::text AND tenant_id IS NULL AND tenant_product_id IS NULL)
        OR (data_scope = 'tenant'::text AND tenant_id IS NOT NULL AND tenant_id <> ''::text AND tenant_product_id IS NULL)
        OR (
            data_scope = 'tenant_product'::text
            AND tenant_id IS NOT NULL AND tenant_id <> ''::text
            AND tenant_product_id IS NOT NULL AND tenant_product_id <> ''::text
        )
    )
);

ALTER TABLE ONLY public.forge_messaging_business_config
    ADD CONSTRAINT forge_messaging_business_config_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.forge_messaging_business_config
    ADD CONSTRAINT forge_messaging_business_config_scope_kind_provider_key UNIQUE NULLS NOT DISTINCT (data_scope, tenant_id, tenant_product_id, kind, provider_key);

CREATE INDEX forge_messaging_business_config_tenant_product_idx
    ON public.forge_messaging_business_config USING btree (tenant_product_id)
    WHERE tenant_product_id IS NOT NULL;
