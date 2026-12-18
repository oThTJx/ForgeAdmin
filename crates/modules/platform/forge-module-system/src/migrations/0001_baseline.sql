CREATE TABLE public.forge_api_keys (
    id text NOT NULL,
    actor text NOT NULL,
    prefix text NOT NULL,
    secret_hash text NOT NULL,
    scopes jsonb DEFAULT '[]'::jsonb NOT NULL,
    tenant_scope text DEFAULT 'global'::text NOT NULL,
    tenant_id text,
    expires_at_unix bigint,
    revoked boolean DEFAULT false NOT NULL,
    last_used_at_unix bigint,
    created_at_unix bigint NOT NULL,
    tenant_product_id text,
    feature text,
    CONSTRAINT forge_api_keys_tenant_check CHECK (
        (tenant_scope = 'tenant'::text AND tenant_id IS NOT NULL AND tenant_id <> ''::text)
        OR (tenant_scope = 'global'::text AND tenant_id IS NULL)
    )
);

CREATE TABLE public.forge_mfa_pending (
    token text NOT NULL,
    user_id text NOT NULL,
    client_ip text,
    factors jsonb DEFAULT '[]'::jsonb NOT NULL,
    expires_at_unix bigint NOT NULL
);

CREATE TABLE public.forge_user_mfa (
    user_id text NOT NULL,
    totp_ciphertext bytea NOT NULL,
    last_timestep bigint,
    recovery_hashes jsonb DEFAULT '[]'::jsonb NOT NULL,
    enabled_at_unix bigint NOT NULL,
    confirmed boolean DEFAULT false NOT NULL
);

CREATE TABLE public.forge_webauthn_credentials (
    id text NOT NULL,
    user_id text NOT NULL,
    public_key bytea NOT NULL,
    sign_count bigint DEFAULT 0 NOT NULL,
    origin text NOT NULL,
    revoked boolean DEFAULT false NOT NULL,
    created_at_unix bigint NOT NULL
);

ALTER TABLE ONLY public.forge_api_keys
    ADD CONSTRAINT forge_api_keys_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.forge_api_keys
    ADD CONSTRAINT forge_api_keys_prefix_key UNIQUE (prefix);

ALTER TABLE ONLY public.forge_mfa_pending
    ADD CONSTRAINT forge_mfa_pending_pkey PRIMARY KEY (token);

ALTER TABLE ONLY public.forge_user_mfa
    ADD CONSTRAINT forge_user_mfa_pkey PRIMARY KEY (user_id);

ALTER TABLE ONLY public.forge_webauthn_credentials
    ADD CONSTRAINT forge_webauthn_credentials_pkey PRIMARY KEY (id);

CREATE INDEX forge_api_keys_actor_idx ON public.forge_api_keys USING btree (actor);

CREATE INDEX forge_api_keys_tenant_idx ON public.forge_api_keys USING btree (tenant_id)
    WHERE tenant_id IS NOT NULL;

CREATE INDEX forge_webauthn_user_idx ON public.forge_webauthn_credentials USING btree (user_id);

CREATE TABLE public.forge_tenant_product_instances (
    id text NOT NULL,
    tenant_id text NOT NULL,
    product_id text NOT NULL,
    status text DEFAULT 'active'::text NOT NULL,
    assigned_at_unix_ms bigint DEFAULT 0 NOT NULL,
    updated_at_unix_ms bigint DEFAULT 0 NOT NULL,
    CONSTRAINT forge_tenant_product_instances_pkey PRIMARY KEY (id),
    CONSTRAINT forge_tenant_product_instances_tenant_nonempty CHECK (tenant_id <> ''),
    CONSTRAINT forge_tenant_product_instances_product_nonempty CHECK (product_id <> ''),
    CONSTRAINT forge_tenant_product_instances_status_check CHECK (
        status = ANY (ARRAY['active'::text, 'disabled'::text, 'uninstalled'::text])
    ),
    CONSTRAINT forge_tenant_product_instances_tenant_product_key UNIQUE (tenant_id, product_id)
);

CREATE INDEX forge_tenant_product_instances_tenant_idx
    ON public.forge_tenant_product_instances USING btree (tenant_id, status);

CREATE TABLE public.forge_products (
    id text NOT NULL,
    title text NOT NULL,
    title_i18n jsonb NOT NULL DEFAULT '{}'::jsonb,
    icon text,
    sort integer NOT NULL DEFAULT 0,
    home_path text NOT NULL DEFAULT '',
    created_at bigint NOT NULL DEFAULT 0,
    updated_at bigint NOT NULL DEFAULT 0,
    CONSTRAINT forge_products_pkey PRIMARY KEY (id)
);

CREATE TABLE public.forge_product_apps (
    product_id text NOT NULL,
    app_key text NOT NULL,
    CONSTRAINT forge_product_apps_pkey PRIMARY KEY (product_id, app_key),
    CONSTRAINT forge_product_apps_fk FOREIGN KEY (product_id)
        REFERENCES public.forge_products(id) ON DELETE CASCADE
);

CREATE TABLE public.forge_product_includes (
    product_id text NOT NULL,
    app_key text NOT NULL,
    disabled jsonb NOT NULL DEFAULT '[]'::jsonb,
    CONSTRAINT forge_product_includes_pkey PRIMARY KEY (product_id, app_key),
    CONSTRAINT forge_product_includes_fk FOREIGN KEY (product_id)
        REFERENCES public.forge_products(id) ON DELETE CASCADE
);

CREATE TABLE public.forge_product_features (
    product_id text NOT NULL,
    feature_id text NOT NULL,
    CONSTRAINT forge_product_features_pkey PRIMARY KEY (product_id, feature_id),
    CONSTRAINT forge_product_features_fk FOREIGN KEY (product_id)
        REFERENCES public.forge_products(id) ON DELETE CASCADE
);

CREATE TABLE public.forge_product_catalog_version (
    id integer NOT NULL,
    version bigint NOT NULL DEFAULT 1,
    CONSTRAINT forge_product_catalog_version_pkey PRIMARY KEY (id),
    CONSTRAINT forge_product_catalog_version_singleton CHECK (id = 1)
);

INSERT INTO public.forge_product_catalog_version (id, version)
VALUES (1, 1)
ON CONFLICT (id) DO NOTHING;

CREATE TABLE public.forge_product_capability_menus (
    product_id text NOT NULL,
    menu_id text NOT NULL,
    CONSTRAINT forge_product_capability_menus_pkey PRIMARY KEY (product_id, menu_id),
    CONSTRAINT forge_product_capability_menus_fk FOREIGN KEY (product_id)
        REFERENCES public.forge_products(id) ON DELETE CASCADE
);

CREATE TABLE public.forge_tenant_entitlements (
    tenant_id text NOT NULL,
    tenant_product_id text NOT NULL,
    features jsonb DEFAULT '[]'::jsonb NOT NULL,
    quotas jsonb DEFAULT '{}'::jsonb NOT NULL,
    trial_ends_at_unix bigint,
    status text DEFAULT 'active'::text NOT NULL,
    updated_at_unix bigint DEFAULT 0 NOT NULL,
    CONSTRAINT forge_tenant_entitlements_pkey PRIMARY KEY (tenant_product_id),
    CONSTRAINT forge_tenant_entitlements_tenant_nonempty CHECK (tenant_id <> ''),
    CONSTRAINT forge_tenant_entitlements_status_check CHECK (
        status = ANY (ARRAY['active'::text, 'trial'::text, 'suspended'::text, 'expired'::text])
    )
);

CREATE INDEX forge_tenant_entitlements_tenant_idx
    ON public.forge_tenant_entitlements USING btree (tenant_id);

CREATE TABLE public.forge_usage_events (
    tenant_id text NOT NULL,
    tenant_product_id text NOT NULL,
    event_id text NOT NULL,
    metric text NOT NULL,
    amount bigint NOT NULL,
    occurred_at_unix bigint NOT NULL,
    CONSTRAINT forge_usage_events_pkey PRIMARY KEY (tenant_product_id, event_id),
    CONSTRAINT forge_usage_events_tenant_nonempty CHECK (tenant_id <> '')
);

CREATE INDEX forge_usage_events_metric_idx
    ON public.forge_usage_events USING btree (tenant_product_id, metric, occurred_at_unix);

CREATE INDEX forge_usage_events_tenant_idx
    ON public.forge_usage_events USING btree (tenant_id, occurred_at_unix);

CREATE TABLE public.forge_usage_daily (
    tenant_id text NOT NULL,
    tenant_product_id text NOT NULL,
    metric text NOT NULL,
    day date NOT NULL,
    total bigint DEFAULT 0 NOT NULL,
    CONSTRAINT forge_usage_daily_pkey PRIMARY KEY (tenant_product_id, metric, day),
    CONSTRAINT forge_usage_daily_tenant_nonempty CHECK (tenant_id <> '')
);

CREATE TABLE public.forge_read_model_tenant (
    tenant_id text PRIMARY KEY,
    name text NOT NULL,
    status text NOT NULL,
    members bigint NOT NULL DEFAULT 0,
    updated_at_unix bigint NOT NULL DEFAULT 0
);

CREATE TABLE public.forge_read_model_product (
    id text PRIMARY KEY,
    tenant_id text NOT NULL,
    product_id text NOT NULL,
    status text NOT NULL,
    updated_at_unix bigint NOT NULL DEFAULT 0
);

CREATE INDEX forge_read_model_product_tenant_idx
    ON public.forge_read_model_product (tenant_id);

CREATE TABLE public.forge_scim_users (
    tenant_id text NOT NULL,
    external_id text NOT NULL,
    user_id text NOT NULL,
    active boolean NOT NULL DEFAULT true,
    user_name text NOT NULL DEFAULT '',
    email text NOT NULL DEFAULT '',
    updated_at_unix bigint NOT NULL DEFAULT 0,
    PRIMARY KEY (tenant_id, external_id)
);
