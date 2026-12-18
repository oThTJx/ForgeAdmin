CREATE SEQUENCE IF NOT EXISTS public.forge_ai_budget_reservation_reservation_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


CREATE TABLE public.forge_ai_attempt (
    tenant_product_id text DEFAULT NULLIF(current_setting('app.tenant_product_id', true), '') NOT NULL,
    invocation_id text NOT NULL,
    tenant_id text,
    attempt_index integer NOT NULL,
    deployment_id text NOT NULL,
    credential_id text,
    admission_scope text NOT NULL,
    admission_decision text NOT NULL,
    rate_delayed_ms bigint DEFAULT 0 NOT NULL,
    status text NOT NULL,
    error_code text,
    latency_ms bigint DEFAULT 0 NOT NULL,
    outcome_unknown boolean DEFAULT false NOT NULL
);

CREATE TABLE public.forge_ai_budget_policy (
    id text NOT NULL,
    version bigint DEFAULT 1 NOT NULL,
    name text NOT NULL,
    tenant_id text,
    route text,
    description text,
    budget_window text DEFAULT 'month'::text NOT NULL,
    budget_micros bigint NOT NULL,
    hard_stop boolean DEFAULT true NOT NULL,
    alert_thresholds_bps jsonb DEFAULT '[5000, 8000, 10000]'::jsonb NOT NULL,
    status text DEFAULT 'active'::text NOT NULL,
    created_at_unix_ms bigint DEFAULT 0 NOT NULL,
    updated_at_unix_ms bigint DEFAULT 0 NOT NULL,
    CONSTRAINT ck_budget_policy_window CHECK ((budget_window = ANY (ARRAY['day'::text, 'month'::text]))),
    CONSTRAINT ck_budget_policy_status CHECK ((status = ANY (ARRAY['active'::text, 'disabled'::text])))
);

CREATE TABLE public.forge_ai_budget_ledger (
    tenant_product_id text DEFAULT NULLIF(current_setting('app.tenant_product_id', true), '') NOT NULL,
    tenant_id text DEFAULT NULLIF(current_setting('app.tenant_id', true), '') NOT NULL,
    policy_id text NOT NULL,
    window_start_unix_ms bigint NOT NULL,
    spent_micros bigint DEFAULT 0 NOT NULL,
    updated_at_unix_ms bigint DEFAULT 0 NOT NULL
);

CREATE TABLE public.forge_ai_budget_reservation (
    tenant_product_id text DEFAULT NULLIF(current_setting('app.tenant_product_id', true), '') NOT NULL,
    tenant_id text DEFAULT NULLIF(current_setting('app.tenant_id', true), '') NOT NULL,
    reservation_id bigint NOT NULL,
    policy_id text NOT NULL,
    request_id text NOT NULL,
    window_start_unix_ms bigint NOT NULL,
    reserved_micros bigint NOT NULL,
    status text DEFAULT 'reserved'::text NOT NULL,
    expires_at_unix_ms bigint NOT NULL,
    created_at_unix_ms bigint DEFAULT 0 NOT NULL,
    CONSTRAINT ck_budget_reservation_status CHECK ((status = ANY (ARRAY['reserved'::text, 'settled'::text, 'released'::text])))
);

CREATE TABLE public.forge_ai_budget_alert_event (
    tenant_product_id text DEFAULT NULLIF(current_setting('app.tenant_product_id', true), '') NOT NULL,
    tenant_id text DEFAULT NULLIF(current_setting('app.tenant_id', true), '') NOT NULL,
    policy_id text NOT NULL,
    window_start_unix_ms bigint NOT NULL,
    threshold_bps integer NOT NULL,
    spent_micros bigint NOT NULL,
    created_at_unix_ms bigint NOT NULL
);

CREATE TABLE public.forge_ai_conformance_run (
    id text NOT NULL,
    deployment_id text NOT NULL,
    adapter_id text NOT NULL,
    status text NOT NULL,
    detail jsonb DEFAULT '{}'::jsonb NOT NULL,
    ran_at_unix_ms bigint DEFAULT 0 NOT NULL
);

CREATE TABLE public.forge_ai_control_plane_meta (
    id smallint DEFAULT 1 NOT NULL,
    published_version bigint DEFAULT 0 NOT NULL,
    seed_id text,
    seed_version integer,
    CONSTRAINT forge_ai_control_plane_meta_id_check CHECK ((id = 1))
);

CREATE TABLE public.forge_ai_invocation (
    tenant_product_id text DEFAULT NULLIF(current_setting('app.tenant_product_id', true), '') NOT NULL,
    invocation_id text NOT NULL,
    request_id text NOT NULL,
    route text NOT NULL,
    operation text NOT NULL,
    control_plane_version bigint NOT NULL,
    route_version bigint NOT NULL,
    prompt_snapshot jsonb DEFAULT '{}'::jsonb NOT NULL,
    tenant_id text,
    status text NOT NULL,
    error_code text,
    cost_micros bigint DEFAULT 0 NOT NULL,
    input_tokens bigint DEFAULT 0 NOT NULL,
    output_tokens bigint DEFAULT 0 NOT NULL,
    media_units bigint DEFAULT 0 NOT NULL,
    finish_reason text,
    created_at_unix_ms bigint DEFAULT 0 NOT NULL,
    finished_at_unix_ms bigint
);

CREATE TABLE public.forge_ai_media_job (
    tenant_product_id text DEFAULT NULLIF(current_setting('app.tenant_product_id', true), '') NOT NULL,
    tenant_key text DEFAULT ''::text NOT NULL,
    route text NOT NULL,
    invocation_id text NOT NULL,
    job_id text NOT NULL,
    tenant_id text,
    status text NOT NULL,
    output jsonb,
    error_code text,
    updated_at_unix_ms bigint DEFAULT 0 NOT NULL
);

CREATE TABLE public.forge_ai_model_deployment (
    id text NOT NULL,
    alias text NOT NULL,
    connection_id text NOT NULL,
    upstream_model text NOT NULL,
    operation text NOT NULL,
    enabled boolean DEFAULT true NOT NULL,
    endpoint jsonb NOT NULL,
    capabilities jsonb DEFAULT '{}'::jsonb NOT NULL,
    billing jsonb NOT NULL,
    default_params jsonb DEFAULT '{}'::jsonb NOT NULL,
    conformance text DEFAULT 'unknown'::text NOT NULL,
    version bigint DEFAULT 1 NOT NULL
);

CREATE TABLE public.forge_ai_prompt (
    prompt_key text NOT NULL,
    display_name text NOT NULL,
    locale text,
    variables jsonb DEFAULT '[]'::jsonb NOT NULL,
    output_schema jsonb,
    active_version text,
    version bigint DEFAULT 1 NOT NULL
);

CREATE TABLE public.forge_ai_prompt_version (
    prompt_key text NOT NULL,
    version_id text NOT NULL,
    status text NOT NULL,
    messages jsonb NOT NULL,
    fragments jsonb DEFAULT '[]'::jsonb NOT NULL,
    content_hash text NOT NULL,
    created_by text NOT NULL,
    output_schema jsonb,
    published_at_unix_ms bigint
);

CREATE TABLE public.forge_ai_provider_connection (
    id text NOT NULL,
    data_scope text DEFAULT 'deployment'::text NOT NULL,
    tenant_id text,
    tenant_product_id text,
    preset_id text,
    display_name text NOT NULL,
    base_url text NOT NULL,
    enabled boolean DEFAULT true NOT NULL,
    version bigint DEFAULT 1 NOT NULL,
    created_at_unix_ms bigint DEFAULT 0 NOT NULL,
    updated_at_unix_ms bigint DEFAULT 0 NOT NULL,
    CONSTRAINT forge_ai_provider_connection_data_scope_check CHECK ((data_scope = ANY (ARRAY['deployment'::text, 'tenant'::text, 'tenant_product'::text]))),
    CONSTRAINT forge_ai_provider_connection_scope_tenant_check CHECK (((data_scope = 'deployment'::text AND tenant_id IS NULL AND tenant_product_id IS NULL) OR (data_scope = 'tenant'::text AND tenant_id IS NOT NULL AND tenant_id <> ''::text AND tenant_product_id IS NULL) OR (data_scope = 'tenant_product'::text AND tenant_id IS NOT NULL AND tenant_id <> ''::text AND tenant_product_id IS NOT NULL AND tenant_product_id <> ''::text)))
);

CREATE TABLE public.forge_ai_provider_credential (
    id text NOT NULL,
    connection_id text NOT NULL,
    label text NOT NULL,
    secret_ref jsonb NOT NULL,
    priority integer DEFAULT 0 NOT NULL,
    weight integer DEFAULT 1 NOT NULL,
    enabled boolean DEFAULT true NOT NULL,
    limits jsonb DEFAULT '{}'::jsonb NOT NULL,
    version bigint DEFAULT 1 NOT NULL
);

CREATE TABLE public.forge_ai_rate_limit_policy (
    id text NOT NULL,
    version bigint DEFAULT 1 NOT NULL,
    policy jsonb DEFAULT '{}'::jsonb NOT NULL
);

CREATE TABLE public.forge_ai_route (
    route_key text NOT NULL,
    tenant_id text,
    display_name text NOT NULL,
    operation text NOT NULL,
    requirements jsonb DEFAULT '{}'::jsonb NOT NULL,
    params jsonb DEFAULT '{}'::jsonb NOT NULL,
    prompt_binding jsonb,
    admission_policy_id text,
    budget_policy_id text,
    version bigint DEFAULT 1 NOT NULL
);

CREATE TABLE public.forge_ai_route_target (
    route_key text NOT NULL,
    tenant_id text,
    "position" integer NOT NULL,
    deployment_id text NOT NULL,
    enabled boolean DEFAULT true NOT NULL,
    param_overrides jsonb DEFAULT '{}'::jsonb NOT NULL
);

CREATE TABLE public.forge_ai_usage_daily (
    tenant_product_id text DEFAULT NULLIF(current_setting('app.tenant_product_id', true), '') NOT NULL,
    day date NOT NULL,
    tenant_key text DEFAULT ''::text NOT NULL,
    tenant_id text GENERATED ALWAYS AS (NULLIF(tenant_key, '')) STORED,
    route text NOT NULL,
    deployment_id text NOT NULL,
    invocations bigint DEFAULT 0 NOT NULL,
    input_tokens bigint DEFAULT 0 NOT NULL,
    output_tokens bigint DEFAULT 0 NOT NULL,
    media_units bigint DEFAULT 0 NOT NULL,
    errors bigint DEFAULT 0 NOT NULL,
    cost_micros bigint DEFAULT 0 NOT NULL
);

ALTER TABLE ONLY public.forge_ai_budget_reservation ALTER COLUMN reservation_id SET DEFAULT nextval('public.forge_ai_budget_reservation_reservation_id_seq'::regclass);

ALTER TABLE ONLY public.forge_ai_attempt
    ADD CONSTRAINT forge_ai_attempt_pkey PRIMARY KEY (invocation_id, attempt_index);

ALTER TABLE ONLY public.forge_ai_budget_policy
    ADD CONSTRAINT forge_ai_budget_policy_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.forge_ai_budget_ledger
    ADD CONSTRAINT forge_ai_budget_ledger_pkey PRIMARY KEY (policy_id, window_start_unix_ms, tenant_product_id);

ALTER TABLE ONLY public.forge_ai_budget_reservation
    ADD CONSTRAINT forge_ai_budget_reservation_pkey PRIMARY KEY (reservation_id);

ALTER TABLE ONLY public.forge_ai_budget_reservation
    ADD CONSTRAINT uq_budget_reservation_request UNIQUE (policy_id, tenant_product_id, request_id);

ALTER TABLE ONLY public.forge_ai_budget_alert_event
    ADD CONSTRAINT forge_ai_budget_alert_event_pkey PRIMARY KEY (policy_id, window_start_unix_ms, threshold_bps, tenant_product_id);

ALTER TABLE ONLY public.forge_ai_conformance_run
    ADD CONSTRAINT forge_ai_conformance_run_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.forge_ai_control_plane_meta
    ADD CONSTRAINT forge_ai_control_plane_meta_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.forge_ai_invocation
    ADD CONSTRAINT forge_ai_invocation_pkey PRIMARY KEY (invocation_id);

ALTER TABLE ONLY public.forge_ai_media_job
    ADD CONSTRAINT forge_ai_media_job_pkey PRIMARY KEY (tenant_key, route, invocation_id, job_id);

ALTER TABLE ONLY public.forge_ai_model_deployment
    ADD CONSTRAINT forge_ai_model_deployment_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.forge_ai_prompt
    ADD CONSTRAINT forge_ai_prompt_pkey PRIMARY KEY (prompt_key);

ALTER TABLE ONLY public.forge_ai_prompt_version
    ADD CONSTRAINT forge_ai_prompt_version_pkey PRIMARY KEY (prompt_key, version_id);

ALTER TABLE ONLY public.forge_ai_provider_connection
    ADD CONSTRAINT forge_ai_provider_connection_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.forge_ai_provider_connection
    ADD CONSTRAINT forge_ai_provider_connection_scope_id_key
    UNIQUE NULLS NOT DISTINCT (data_scope, tenant_id, tenant_product_id, id);

ALTER TABLE ONLY public.forge_ai_provider_credential
    ADD CONSTRAINT forge_ai_provider_credential_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.forge_ai_rate_limit_policy
    ADD CONSTRAINT forge_ai_rate_limit_policy_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.forge_ai_route
    ADD CONSTRAINT forge_ai_route_scope_uniq
    UNIQUE NULLS NOT DISTINCT (route_key, tenant_id);

ALTER TABLE ONLY public.forge_ai_route_target
    ADD CONSTRAINT forge_ai_route_target_scope_uniq
    UNIQUE NULLS NOT DISTINCT (route_key, tenant_id, "position");

ALTER TABLE ONLY public.forge_ai_usage_daily
    ADD CONSTRAINT forge_ai_usage_daily_pkey PRIMARY KEY (day, tenant_key, route, deployment_id, tenant_product_id);

CREATE INDEX forge_ai_attempt_tenant_idx ON public.forge_ai_attempt USING btree (tenant_id);

CREATE INDEX forge_ai_usage_daily_tenant_idx ON public.forge_ai_usage_daily USING btree (tenant_id);

ALTER TABLE ONLY public.forge_ai_attempt
    ADD CONSTRAINT forge_ai_attempt_invocation_id_fkey FOREIGN KEY (invocation_id) REFERENCES public.forge_ai_invocation(invocation_id) ON DELETE CASCADE;

ALTER TABLE ONLY public.forge_ai_budget_ledger
    ADD CONSTRAINT forge_ai_budget_ledger_policy_id_fkey FOREIGN KEY (policy_id) REFERENCES public.forge_ai_budget_policy(id) ON DELETE CASCADE;

ALTER TABLE ONLY public.forge_ai_budget_reservation
    ADD CONSTRAINT forge_ai_budget_reservation_policy_id_fkey FOREIGN KEY (policy_id) REFERENCES public.forge_ai_budget_policy(id) ON DELETE CASCADE;

ALTER TABLE ONLY public.forge_ai_budget_alert_event
    ADD CONSTRAINT forge_ai_budget_alert_event_policy_id_fkey FOREIGN KEY (policy_id) REFERENCES public.forge_ai_budget_policy(id) ON DELETE CASCADE;

ALTER TABLE ONLY public.forge_ai_model_deployment
    ADD CONSTRAINT forge_ai_model_deployment_connection_id_fkey FOREIGN KEY (connection_id) REFERENCES public.forge_ai_provider_connection(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.forge_ai_prompt_version
    ADD CONSTRAINT forge_ai_prompt_version_prompt_key_fkey FOREIGN KEY (prompt_key) REFERENCES public.forge_ai_prompt(prompt_key) ON DELETE CASCADE;

ALTER TABLE ONLY public.forge_ai_provider_credential
    ADD CONSTRAINT forge_ai_provider_credential_connection_id_fkey FOREIGN KEY (connection_id) REFERENCES public.forge_ai_provider_connection(id) ON DELETE CASCADE;

ALTER TABLE ONLY public.forge_ai_route_target
    ADD CONSTRAINT forge_ai_route_target_deployment_id_fkey FOREIGN KEY (deployment_id) REFERENCES public.forge_ai_model_deployment(id) ON DELETE RESTRICT;

CREATE INDEX forge_ai_invocation_finished_created_idx
    ON public.forge_ai_invocation USING btree (finished_at_unix_ms, created_at_unix_ms)
    WHERE (finished_at_unix_ms IS NOT NULL);

CREATE INDEX forge_ai_budget_reservation_policy_status_idx
    ON public.forge_ai_budget_reservation USING btree (policy_id, status, window_start_unix_ms);

CREATE UNIQUE INDEX forge_ai_budget_policy_scope_window_idx
    ON public.forge_ai_budget_policy USING btree (COALESCE(tenant_id, ''::text), COALESCE(route, ''::text), budget_window);

CREATE UNIQUE INDEX forge_ai_budget_policy_name_idx
    ON public.forge_ai_budget_policy USING btree (name);

CREATE UNIQUE INDEX forge_ai_provider_credential_connection_label_uidx
    ON public.forge_ai_provider_credential USING btree (connection_id, lower(label));

ALTER SEQUENCE public.forge_ai_budget_reservation_reservation_id_seq OWNED BY public.forge_ai_budget_reservation.reservation_id;

-- TenantProduct instance scope indexes (2026-12-18)
CREATE INDEX forge_ai_attempt_tenant_product_idx ON public.forge_ai_attempt USING btree (tenant_product_id);
CREATE INDEX forge_ai_invocation_tenant_product_idx ON public.forge_ai_invocation USING btree (tenant_product_id);
CREATE INDEX forge_ai_media_job_tenant_product_idx ON public.forge_ai_media_job USING btree (tenant_product_id);
CREATE INDEX forge_ai_usage_daily_tenant_product_idx ON public.forge_ai_usage_daily USING btree (tenant_product_id);
CREATE INDEX forge_ai_budget_ledger_tenant_product_idx ON public.forge_ai_budget_ledger USING btree (tenant_product_id);
CREATE INDEX forge_ai_budget_reservation_tenant_product_idx ON public.forge_ai_budget_reservation USING btree (tenant_product_id);
CREATE INDEX forge_ai_budget_alert_event_tenant_product_idx ON public.forge_ai_budget_alert_event USING btree (tenant_product_id);
