CREATE TABLE public.payment_attempts (
    tenant_product_id text DEFAULT NULLIF(current_setting('app.tenant_product_id', true), '') NOT NULL,
    id text NOT NULL,
    tenant_id text NOT NULL,
    method_id text NOT NULL,
    provider text NOT NULL,
    scene text NOT NULL,
    binding_id text NOT NULL,
    application_id text NOT NULL,
    merchant_credential_id text NOT NULL,
    merchant_key_version_id text NOT NULL,
    config_version bigint NOT NULL,
    source text NOT NULL,
    payable_id text NOT NULL,
    out_trade_no text NOT NULL,
    amount_minor bigint NOT NULL,
    currency text NOT NULL,
    status text NOT NULL,
    idempotency_key text NOT NULL,
    request_sha256 text NOT NULL,
    provider_trade_no text,
    client_action_json jsonb,
    failure_code text,
    failure_message text,
    expires_at timestamp with time zone,
    paid_at timestamp with time zone,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    updated_at timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT payment_attempts_amount_minor_check CHECK ((amount_minor > 0)),
    CONSTRAINT payment_attempts_currency_check CHECK ((currency ~ '^[A-Z]{3}$'::text)),
    CONSTRAINT payment_attempts_status_check CHECK ((status = ANY (ARRAY['created'::text, 'submitting'::text, 'pending'::text, 'unknown'::text, 'paid'::text, 'failed'::text, 'closed'::text, 'expired'::text, 'refunding'::text, 'partially_refunded'::text, 'refunded'::text])))
);

CREATE TABLE public.payment_bindings (
    id text NOT NULL,
    public_id text NOT NULL,
    data_scope text DEFAULT 'tenant'::text NOT NULL,
    tenant_id text,
    tenant_product_id text,
    application_id text NOT NULL,
    merchant_credential_id text NOT NULL,
    enabled boolean DEFAULT false NOT NULL,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    updated_at timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT payment_bindings_data_scope_check CHECK ((data_scope = ANY (ARRAY['deployment'::text, 'tenant'::text, 'tenant_product'::text]))),
    CONSTRAINT payment_bindings_scope_tenant_check CHECK (((data_scope = 'deployment'::text AND tenant_id IS NULL AND tenant_product_id IS NULL) OR (data_scope = 'tenant'::text AND tenant_id IS NOT NULL AND tenant_id <> ''::text AND tenant_product_id IS NULL) OR (data_scope = 'tenant_product'::text AND tenant_id IS NOT NULL AND tenant_id <> ''::text AND tenant_product_id IS NOT NULL AND tenant_product_id <> ''::text)))
);

CREATE TABLE public.payment_methods (
    id text NOT NULL,
    data_scope text DEFAULT 'tenant'::text NOT NULL,
    tenant_id text,
    tenant_product_id text,
    binding_id text NOT NULL,
    provider text NOT NULL,
    scene text NOT NULL,
    display_name text NOT NULL,
    allowed_return_urls jsonb DEFAULT '[]'::jsonb NOT NULL,
    enabled boolean DEFAULT false NOT NULL,
    config_version bigint DEFAULT 1 NOT NULL,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    updated_at timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT payment_methods_data_scope_check CHECK ((data_scope = ANY (ARRAY['deployment'::text, 'tenant'::text, 'tenant_product'::text]))),
    CONSTRAINT payment_methods_scope_tenant_check CHECK (((data_scope = 'deployment'::text AND tenant_id IS NULL AND tenant_product_id IS NULL) OR (data_scope = 'tenant'::text AND tenant_id IS NOT NULL AND tenant_id <> ''::text AND tenant_product_id IS NULL) OR (data_scope = 'tenant_product'::text AND tenant_id IS NOT NULL AND tenant_id <> ''::text AND tenant_product_id IS NOT NULL AND tenant_product_id <> ''::text)))
);

CREATE TABLE public.payment_notifications (
    tenant_product_id text DEFAULT NULLIF(current_setting('app.tenant_product_id', true), '') NOT NULL,
    id text NOT NULL,
    tenant_id text NOT NULL,
    binding_id text NOT NULL,
    attempt_id text,
    provider_event_id text NOT NULL,
    event_type text NOT NULL,
    payload_sha256 text NOT NULL,
    sanitized_payload_json jsonb DEFAULT '{}'::jsonb NOT NULL,
    status text NOT NULL,
    error_code text,
    error_message text,
    verified_at timestamp with time zone,
    processed_at timestamp with time zone,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT payment_notifications_status_check CHECK ((status = ANY (ARRAY['verified'::text, 'rejected'::text, 'applied'::text, 'duplicate'::text, 'orphaned'::text])))
);

CREATE TABLE public.payment_rate_limits (
    tenant_product_id text DEFAULT NULLIF(current_setting('app.tenant_product_id', true), '') NOT NULL,
    tenant_id text DEFAULT NULLIF(current_setting('app.tenant_id', true), '') NOT NULL,
    scope_key text NOT NULL,
    window_started_at timestamp with time zone NOT NULL,
    count integer NOT NULL
);

CREATE TABLE public.payment_refunds (
    tenant_product_id text DEFAULT NULLIF(current_setting('app.tenant_product_id', true), '') NOT NULL,
    id text NOT NULL,
    tenant_id text NOT NULL,
    attempt_id text NOT NULL,
    out_refund_no text NOT NULL,
    amount_minor bigint NOT NULL,
    currency text NOT NULL,
    status text NOT NULL,
    provider_refund_id text,
    idempotency_key text NOT NULL,
    request_sha256 text NOT NULL,
    failure_code text,
    failure_message text,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    updated_at timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT payment_refunds_amount_minor_check CHECK ((amount_minor > 0)),
    CONSTRAINT payment_refunds_currency_check CHECK ((currency ~ '^[A-Z]{3}$'::text)),
    CONSTRAINT payment_refunds_status_check CHECK ((status = ANY (ARRAY['created'::text, 'submitting'::text, 'pending'::text, 'unknown'::text, 'succeeded'::text, 'failed'::text, 'closed'::text])))
);

ALTER TABLE ONLY public.payment_attempts
    ADD CONSTRAINT payment_attempts_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.payment_attempts
    ADD CONSTRAINT payment_attempts_provider_binding_id_provider_trade_no_key UNIQUE (provider, binding_id, provider_trade_no);

ALTER TABLE ONLY public.payment_attempts
    ADD CONSTRAINT payment_attempts_tenant_id_out_trade_no_key UNIQUE (tenant_id, tenant_product_id, out_trade_no);

ALTER TABLE ONLY public.payment_attempts
    ADD CONSTRAINT payment_attempts_tenant_id_source_payable_id_idempotency_ke_key UNIQUE (tenant_id, tenant_product_id, source, payable_id, idempotency_key);

ALTER TABLE ONLY public.payment_bindings
    ADD CONSTRAINT payment_bindings_application_id_merchant_credential_id_key UNIQUE (application_id, merchant_credential_id);

ALTER TABLE ONLY public.payment_bindings
    ADD CONSTRAINT payment_bindings_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.payment_bindings
    ADD CONSTRAINT payment_bindings_public_id_key UNIQUE (public_id);

ALTER TABLE ONLY public.payment_methods
    ADD CONSTRAINT payment_methods_binding_id_scene_key UNIQUE (binding_id, scene);

ALTER TABLE ONLY public.payment_methods
    ADD CONSTRAINT payment_methods_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.payment_notifications
    ADD CONSTRAINT payment_notifications_binding_id_provider_event_id_key UNIQUE (binding_id, provider_event_id);

ALTER TABLE ONLY public.payment_notifications
    ADD CONSTRAINT payment_notifications_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.payment_rate_limits
    ADD CONSTRAINT payment_rate_limits_pkey PRIMARY KEY (tenant_product_id, scope_key);

ALTER TABLE ONLY public.payment_refunds
    ADD CONSTRAINT payment_refunds_attempt_id_idempotency_key_key UNIQUE (attempt_id, idempotency_key);

ALTER TABLE ONLY public.payment_refunds
    ADD CONSTRAINT payment_refunds_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.payment_refunds
    ADD CONSTRAINT payment_refunds_tenant_id_out_refund_no_key UNIQUE (tenant_id, tenant_product_id, out_refund_no);

ALTER TABLE ONLY public.payment_attempts
    ADD CONSTRAINT payment_attempts_binding_id_fkey FOREIGN KEY (binding_id) REFERENCES public.payment_bindings(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.payment_attempts
    ADD CONSTRAINT payment_attempts_method_id_fkey FOREIGN KEY (method_id) REFERENCES public.payment_methods(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.payment_bindings
    ADD CONSTRAINT payment_bindings_application_id_fkey FOREIGN KEY (application_id) REFERENCES public.integration_applications(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.payment_bindings
    ADD CONSTRAINT payment_bindings_merchant_credential_id_fkey FOREIGN KEY (merchant_credential_id) REFERENCES public.integration_merchant_credentials(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.payment_methods
    ADD CONSTRAINT payment_methods_binding_id_fkey FOREIGN KEY (binding_id) REFERENCES public.payment_bindings(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.payment_notifications
    ADD CONSTRAINT payment_notifications_attempt_id_fkey FOREIGN KEY (attempt_id) REFERENCES public.payment_attempts(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.payment_notifications
    ADD CONSTRAINT payment_notifications_binding_id_fkey FOREIGN KEY (binding_id) REFERENCES public.payment_bindings(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.payment_refunds
    ADD CONSTRAINT payment_refunds_attempt_id_fkey FOREIGN KEY (attempt_id) REFERENCES public.payment_attempts(id) ON DELETE RESTRICT;

CREATE UNIQUE INDEX payment_attempts_active_payable_idx ON public.payment_attempts USING btree (tenant_id, tenant_product_id, source, payable_id) WHERE (status = ANY (ARRAY['created'::text, 'submitting'::text, 'pending'::text, 'unknown'::text]));

CREATE INDEX payment_attempts_payable_idx ON public.payment_attempts USING btree (tenant_id, source, payable_id, created_at DESC);

CREATE INDEX payment_attempts_status_idx ON public.payment_attempts USING btree (tenant_id, status, updated_at DESC);

CREATE INDEX payment_bindings_tenant_idx ON public.payment_bindings USING btree (tenant_id, enabled);

CREATE INDEX payment_bindings_scope_idx ON public.payment_bindings USING btree (data_scope, tenant_id, tenant_product_id, enabled);

CREATE INDEX payment_methods_tenant_enabled_idx ON public.payment_methods USING btree (tenant_id, enabled, provider, scene);

CREATE INDEX payment_methods_scope_idx ON public.payment_methods USING btree (data_scope, tenant_id, tenant_product_id, enabled, provider, scene);

CREATE INDEX payment_notifications_status_idx ON public.payment_notifications USING btree (tenant_id, status, created_at DESC);

CREATE INDEX payment_rate_limits_window_idx ON public.payment_rate_limits USING btree (window_started_at);
CREATE INDEX payment_rate_limits_tenant_product_idx ON public.payment_rate_limits USING btree (tenant_product_id);

CREATE INDEX payment_refunds_status_idx ON public.payment_refunds USING btree (tenant_id, status, created_at DESC);

-- TenantProduct instance scope indexes (2026-12-18)
CREATE INDEX payment_attempts_tenant_product_idx ON public.payment_attempts USING btree (tenant_product_id);
CREATE INDEX payment_notifications_tenant_product_idx ON public.payment_notifications USING btree (tenant_product_id);
CREATE INDEX payment_refunds_tenant_product_idx ON public.payment_refunds USING btree (tenant_product_id);
