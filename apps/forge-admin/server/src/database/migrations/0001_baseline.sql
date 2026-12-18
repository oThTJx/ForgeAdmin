CREATE SEQUENCE public.forge_notifications_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

CREATE TABLE public.agent_run (
    id text NOT NULL,
    kind text NOT NULL,
    status text NOT NULL,
    input jsonb NOT NULL,
    current_step integer DEFAULT 0 NOT NULL,
    artifacts jsonb DEFAULT '[]'::jsonb NOT NULL,
    created_by jsonb NOT NULL,
    tenant text,
    last_checkpoint jsonb,
    idempotency_key text,
    completed_at bigint
);

CREATE TABLE public.agent_run_step (
    run_id text NOT NULL,
    step integer NOT NULL,
    output jsonb NOT NULL
);

CREATE TABLE public.forge_audit (
    id text NOT NULL,
    at_unix bigint NOT NULL,
    data_scope text DEFAULT 'tenant'::text NOT NULL,
    tenant_id text,
    actor_user_id text,
    resource_id text NOT NULL,
    record_id text,
    action text NOT NULL,
    before jsonb,
    after jsonb,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT forge_audit_data_scope_check CHECK ((data_scope = ANY (ARRAY['deployment'::text, 'tenant'::text]))),
    CONSTRAINT forge_audit_tenant_nonempty CHECK (((tenant_id IS NULL) OR (tenant_id <> ''::text))),
    CONSTRAINT forge_audit_scope_tenant_ck CHECK ((((data_scope = 'deployment'::text) AND (tenant_id IS NULL)) OR ((data_scope = 'tenant'::text) AND (tenant_id IS NOT NULL))))
);

CREATE TABLE public.forge_captchas (
    id text NOT NULL,
    code text NOT NULL,
    expires_at bigint NOT NULL
);

CREATE TABLE public.forge_depts (
    id text NOT NULL,
    parent_id text,
    name text NOT NULL,
    sort integer DEFAULT 0 NOT NULL,
    status text DEFAULT 'active'::text NOT NULL,
    data_scope text DEFAULT 'tenant'::text NOT NULL,
    tenant_id text,
    CONSTRAINT forge_depts_data_scope_check CHECK ((data_scope = ANY (ARRAY['deployment'::text, 'tenant'::text]))),
    CONSTRAINT forge_depts_tenant_nonempty CHECK (((tenant_id IS NULL) OR (tenant_id <> ''::text))),
    CONSTRAINT forge_depts_scope_tenant_ck CHECK ((((data_scope = 'deployment'::text) AND (tenant_id IS NULL)) OR ((data_scope = 'tenant'::text) AND (tenant_id IS NOT NULL))))
);

CREATE TABLE public.forge_tenants (
    id text NOT NULL,
    name text NOT NULL,
    status text DEFAULT 'active'::text NOT NULL,
    description text,
    created_at bigint DEFAULT 0 NOT NULL,
    updated_at bigint DEFAULT 0 NOT NULL,
    CONSTRAINT forge_tenants_status_check CHECK ((status = ANY (ARRAY['active'::text, 'disabled'::text, 'suspended'::text, 'pending_deletion'::text])))
);

CREATE TABLE public.forge_dict_items (
    id text NOT NULL,
    type_code text NOT NULL,
    label text NOT NULL,
    value text NOT NULL,
    sort integer DEFAULT 0 NOT NULL,
    label_i18n jsonb DEFAULT '{}'::jsonb NOT NULL,
    data_scope text DEFAULT 'tenant'::text NOT NULL,
    tenant_id text,
    CONSTRAINT forge_dict_items_data_scope_check CHECK ((data_scope = ANY (ARRAY['deployment'::text, 'tenant'::text]))),
    CONSTRAINT forge_dict_items_tenant_nonempty CHECK (((tenant_id IS NULL) OR (tenant_id <> ''::text))),
    CONSTRAINT forge_dict_items_scope_tenant_ck CHECK ((((data_scope = 'deployment'::text) AND (tenant_id IS NULL)) OR ((data_scope = 'tenant'::text) AND (tenant_id IS NOT NULL))))
);

CREATE TABLE public.forge_dict_types (
    id text NOT NULL,
    code text NOT NULL,
    name text NOT NULL,
    data_scope text DEFAULT 'tenant'::text NOT NULL,
    tenant_id text,
    CONSTRAINT forge_dict_types_data_scope_check CHECK ((data_scope = ANY (ARRAY['deployment'::text, 'tenant'::text]))),
    CONSTRAINT forge_dict_types_tenant_nonempty CHECK (((tenant_id IS NULL) OR (tenant_id <> ''::text))),
    CONSTRAINT forge_dict_types_scope_tenant_ck CHECK ((((data_scope = 'deployment'::text) AND (tenant_id IS NULL)) OR ((data_scope = 'tenant'::text) AND (tenant_id IS NOT NULL))))
);

CREATE TABLE public.forge_file_upload_intents (
    id text NOT NULL,
    object_key text NOT NULL,
    filename text NOT NULL,
    content_type text NOT NULL,
    expected_size bigint NOT NULL,
    uploaded_by text NOT NULL,
    expires_at_unix bigint NOT NULL,
    completed_at_unix bigint,
    storage_provider text DEFAULT 'local'::text NOT NULL,
    storage_fingerprint text DEFAULT 'unavailable'::text NOT NULL,
    cleanup_attempted_at_unix bigint,
    cleanup_error text,
    policy_snapshot jsonb NOT NULL,
    phase text DEFAULT 'pending'::text NOT NULL,
    upload_lease_until_unix bigint,
    uploaded_at_unix bigint,
    expected_sha256 text,
    data_scope text DEFAULT 'tenant'::text NOT NULL,
    tenant_id text DEFAULT 'default'::text NOT NULL,
    delivery text DEFAULT 'api_proxy'::text NOT NULL,
    file_id text,
    CONSTRAINT forge_file_upload_intents_data_scope_check CHECK ((data_scope = ANY (ARRAY['deployment'::text, 'tenant'::text]))),
    CONSTRAINT forge_file_upload_intents_scope_tenant_ck CHECK ((((data_scope = 'deployment'::text) AND (tenant_id = ''::text)) OR ((data_scope = 'tenant'::text) AND (tenant_id <> ''::text))))
);

CREATE TABLE public.forge_files (
    id text NOT NULL,
    name text NOT NULL,
    stored_name text NOT NULL,
    size bigint NOT NULL,
    content_type text,
    sha256 text NOT NULL,
    uploaded_by text,
    created_at_unix bigint NOT NULL,
    storage_provider text DEFAULT 'local'::text NOT NULL,
    storage_fingerprint text DEFAULT 'unavailable'::text NOT NULL,
    format text,
    policy_key text,
    policy_revision bigint,
    image_width integer,
    image_height integer,
    image_pixels bigint,
    data_scope text DEFAULT 'tenant'::text NOT NULL,
    tenant_id text DEFAULT 'default'::text NOT NULL,
    deleted_at_unix bigint,
    CONSTRAINT forge_files_data_scope_check CHECK ((data_scope = ANY (ARRAY['deployment'::text, 'tenant'::text]))),
    CONSTRAINT forge_files_scope_tenant_ck CHECK ((((data_scope = 'deployment'::text) AND (tenant_id = ''::text)) OR ((data_scope = 'tenant'::text) AND (tenant_id <> ''::text))))
);

CREATE TABLE public.forge_idempotency_keys (
    key text NOT NULL,
    status integer,
    content_type text,
    body bytea,
    expires_at bigint NOT NULL,
    created_at bigint NOT NULL
);

CREATE TABLE public.forge_job_runs (
    id text NOT NULL,
    job_id text NOT NULL,
    tenant_id text,
    name text NOT NULL,
    attempt integer DEFAULT 0 NOT NULL,
    delivery integer DEFAULT 1 NOT NULL,
    worker_id text DEFAULT ''::text NOT NULL,
    status text NOT NULL,
    scheduled_for timestamp with time zone,
    started_at timestamp with time zone NOT NULL,
    finished_at timestamp with time zone,
    duration_ms bigint,
    error text,
    trace_id text,
    schedule_id text
);

CREATE TABLE public.forge_job_schedules (
    id text NOT NULL,
    job text NOT NULL,
    cron text NOT NULL,
    payload jsonb DEFAULT '{}'::jsonb NOT NULL,
    enabled boolean DEFAULT true NOT NULL,
    timezone text DEFAULT 'UTC'::text NOT NULL,
    priority integer DEFAULT 0 NOT NULL,
    misfire_policy text DEFAULT 'catch_up_once'::text NOT NULL,
    next_fire_at timestamp with time zone DEFAULT now() NOT NULL,
    leased_until timestamp with time zone,
    lease_token text,
    last_fire_at timestamp with time zone,
    last_error text,
    last_error_at timestamp with time zone,
    needs_rebaseline boolean DEFAULT false NOT NULL,
    enqueued_by jsonb
);

CREATE TABLE public.forge_jobs (
    id text NOT NULL,
    name text NOT NULL,
    payload jsonb NOT NULL,
    attempt integer NOT NULL,
    enqueued_by jsonb,
    tenant_scope text NOT NULL,
    tenant_id text,
    tenant_product_id text,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    available_at timestamp with time zone DEFAULT now() NOT NULL,
    locked_until timestamp with time zone,
    locked_by text,
    status text DEFAULT 'pending'::text NOT NULL,
    priority integer DEFAULT 0 NOT NULL,
    unique_key text,
    enqueue_id text,
    deliveries integer DEFAULT 0 NOT NULL,
    lease_token text,
    schedule_id text,
    last_error text,
    last_failed_at timestamp with time zone,
    trace_context jsonb,
    CONSTRAINT forge_jobs_tenant_scope_check CHECK (
        (tenant_scope = 'tenant'::text AND tenant_id IS NOT NULL AND tenant_id <> ''::text)
        OR (tenant_scope = 'global'::text AND tenant_id IS NULL AND tenant_product_id IS NULL)
    )
);

CREATE TABLE public.forge_jobs_dead (
    id text NOT NULL,
    name text NOT NULL,
    payload jsonb NOT NULL,
    attempt integer NOT NULL,
    enqueued_by jsonb,
    tenant_scope text NOT NULL,
    tenant_id text,
    tenant_product_id text,
    trace_context jsonb,
    last_error text NOT NULL,
    failed_at timestamp with time zone DEFAULT now() NOT NULL,
    deliveries integer DEFAULT 0 NOT NULL,
    enqueued_at timestamp with time zone,
    CONSTRAINT forge_jobs_dead_tenant_scope_check CHECK (
        (tenant_scope = 'tenant'::text AND tenant_id IS NOT NULL AND tenant_id <> ''::text)
        OR (tenant_scope = 'global'::text AND tenant_id IS NULL AND tenant_product_id IS NULL)
    )
);

CREATE TABLE public.forge_login_attempts (
    key text NOT NULL,
    failures integer NOT NULL,
    locked_until bigint,
    updated_at bigint NOT NULL
);

CREATE TABLE public.forge_login_logs (
    id text NOT NULL,
    username text NOT NULL,
    user_id text,
    success boolean NOT NULL,
    message text NOT NULL,
    at_unix bigint NOT NULL,
    entry text,
    data_scope text DEFAULT 'tenant'::text NOT NULL,
    tenant_id text,
    attempted_tenant_id text,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT forge_login_logs_data_scope_check CHECK ((data_scope = ANY (ARRAY['deployment'::text, 'tenant'::text]))),
    CONSTRAINT forge_login_logs_tenant_nonempty CHECK (((tenant_id IS NULL) OR (tenant_id <> ''::text))),
    CONSTRAINT forge_login_logs_attempted_tenant_nonempty CHECK (((attempted_tenant_id IS NULL) OR (attempted_tenant_id <> ''::text))),
    CONSTRAINT forge_login_logs_scope_tenant_ck CHECK ((((data_scope = 'deployment'::text) AND (tenant_id IS NULL)) OR ((data_scope = 'tenant'::text) AND (tenant_id IS NOT NULL))))
);

CREATE TABLE public.forge_menus (
    id text NOT NULL,
    parent_id text,
    title text NOT NULL,
    path text,
    component_key text,
    permission text,
    menu_type text DEFAULT 'menu'::text NOT NULL,
    sort integer DEFAULT 0 NOT NULL,
    visible boolean DEFAULT true NOT NULL,
    owner_id text,
    title_i18n jsonb DEFAULT '{}'::jsonb NOT NULL,
    icon text,
    redirect text,
    active_path text,
    link_url text,
    iframe boolean DEFAULT false NOT NULL,
    enabled boolean DEFAULT true NOT NULL,
    keep_alive boolean DEFAULT true NOT NULL,
    fixed_tab boolean DEFAULT false NOT NULL,
    hide_tab boolean DEFAULT false NOT NULL,
    always_show boolean DEFAULT true NOT NULL,
    badge_dot boolean DEFAULT false NOT NULL,
    badge_text text,
    query_params jsonb DEFAULT '{}'::jsonb NOT NULL,
    description text,
    surface text DEFAULT 'control'::text NOT NULL,
    admin_edited boolean DEFAULT false NOT NULL,
    CONSTRAINT forge_menus_parent_not_self CHECK (((parent_id IS NULL) OR (parent_id <> id))),
    CONSTRAINT forge_menus_type_check CHECK ((menu_type = ANY (ARRAY['dir'::text, 'menu'::text, 'button'::text, 'link'::text]))),
    CONSTRAINT forge_menus_surface_check CHECK ((surface = ANY (ARRAY['control'::text, 'base'::text, 'capability'::text])))
);

CREATE TABLE public.forge_notifications (
    id text NOT NULL,
    data_scope text DEFAULT 'tenant'::text NOT NULL,
    tenant_id text DEFAULT 'default'::text NOT NULL,
    user_id text NOT NULL,
    title text NOT NULL,
    body text NOT NULL,
    level text DEFAULT 'info'::text NOT NULL,
    link text,
    read_at bigint,
    created_at bigint NOT NULL,
    category text DEFAULT 'system'::text NOT NULL,
    campaign_id text,
    source_module text,
    payload_json jsonb,
    recipient_kind text DEFAULT 'operator'::text NOT NULL,
    seq bigint DEFAULT nextval('public.forge_notifications_seq'::regclass) NOT NULL,
    CONSTRAINT forge_notifications_data_scope_check CHECK ((data_scope = ANY (ARRAY['deployment'::text, 'tenant'::text]))),
    CONSTRAINT forge_notifications_scope_tenant_ck CHECK ((((data_scope = 'deployment'::text) AND (tenant_id = ''::text)) OR ((data_scope = 'tenant'::text) AND (tenant_id <> ''::text))))
);

CREATE TABLE public.forge_outbox (
    id text NOT NULL,
    name text NOT NULL,
    version integer NOT NULL,
    occurred_at_ms bigint NOT NULL,
    tenant_scope text NOT NULL,
    tenant_id text,
    tenant_product_id text,
    actor text,
    trace_context jsonb DEFAULT '{}'::jsonb NOT NULL,
    payload jsonb NOT NULL,
    attempt integer DEFAULT 0 NOT NULL,
    status text DEFAULT 'pending'::text NOT NULL,
    last_error text,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    published_at timestamp with time zone,
    claimed_at timestamp with time zone,
    claim_expires_at timestamp with time zone,
    CONSTRAINT forge_outbox_tenant_scope_check CHECK (
        (tenant_scope = 'tenant'::text AND tenant_id IS NOT NULL AND tenant_id <> ''::text)
        OR (tenant_scope = 'global'::text AND tenant_id IS NULL AND tenant_product_id IS NULL)
    )
);

CREATE TABLE public.forge_activation_tickets (
    id text NOT NULL,
    email text NOT NULL,
    user_id text,
    token_hash text NOT NULL,
    expires_at_unix bigint,
    accepted_at_unix bigint,
    revoked_at_unix bigint,
    created_at_unix bigint NOT NULL,
    CONSTRAINT forge_activation_tickets_pkey PRIMARY KEY (id)
);

CREATE INDEX forge_activation_tickets_active_idx
    ON public.forge_activation_tickets USING btree (email, user_id)
    WHERE accepted_at_unix IS NULL AND revoked_at_unix IS NULL;

CREATE TABLE public.forge_activation_outbox (
    id text NOT NULL,
    topic text NOT NULL,
    email text NOT NULL,
    user_id text NOT NULL,
    invitation_id text NOT NULL,
    payload jsonb DEFAULT '{}'::jsonb NOT NULL,
    status text DEFAULT 'pending'::text NOT NULL,
    attempts integer DEFAULT 0 NOT NULL,
    last_error text,
    created_at_unix bigint NOT NULL,
    delivered_at_unix bigint,
    CONSTRAINT forge_activation_outbox_pkey PRIMARY KEY (id),
    CONSTRAINT forge_activation_outbox_status_check CHECK (
        status = ANY (ARRAY['pending'::text, 'claimed'::text, 'delivered'::text])
    )
);

CREATE INDEX forge_activation_outbox_pending_idx
    ON public.forge_activation_outbox USING btree (created_at_unix)
    WHERE status = 'pending'::text;

CREATE TABLE public.forge_roles (
    id text NOT NULL,
    scope text DEFAULT 'tenant'::text NOT NULL,
    tenant_id text,
    system boolean DEFAULT false NOT NULL,
    name text NOT NULL,
    menu_ids jsonb DEFAULT '[]'::jsonb NOT NULL,
    permission_codes jsonb DEFAULT '[]'::jsonb NOT NULL,
    remark text,
    status text DEFAULT 'active'::text NOT NULL,
    sort integer DEFAULT 0 NOT NULL,
    data_scope text DEFAULT 'self'::text NOT NULL,
    dept_ids jsonb DEFAULT '[]'::jsonb NOT NULL,
    created_at bigint DEFAULT 0 NOT NULL,
    updated_at bigint DEFAULT 0 NOT NULL,
    CONSTRAINT forge_roles_scope_check CHECK ((scope = ANY (ARRAY['deployment'::text, 'tenant'::text]))),
    CONSTRAINT forge_roles_scope_tenant_check CHECK ((((scope = 'tenant'::text) AND (tenant_id IS NOT NULL) AND (tenant_id <> ''::text)) OR ((scope = 'deployment'::text) AND (tenant_id IS NULL))))
);

CREATE TABLE public.forge_saved_views (
    id text NOT NULL,
    tenant_id text NOT NULL,
    resource_id text NOT NULL,
    name text NOT NULL,
    owner_user_id text NOT NULL,
    visibility text NOT NULL,
    columns jsonb DEFAULT '[]'::jsonb NOT NULL,
    filters jsonb DEFAULT 'null'::jsonb NOT NULL,
    sort jsonb DEFAULT '[]'::jsonb NOT NULL,
    schema_version integer NOT NULL,
    created_at_unix bigint NOT NULL,
    updated_at_unix bigint NOT NULL,
    CONSTRAINT forge_saved_views_tenant_nonempty CHECK ((tenant_id <> ''::text))
);

CREATE TABLE public.forge_seed_history (
    seed_id text NOT NULL,
    version bigint NOT NULL,
    checksum text NOT NULL,
    applied_at_unix bigint NOT NULL
);

CREATE TABLE public.forge_sessions (
    session_id text NOT NULL,
    user_id text NOT NULL,
    perm_version bigint NOT NULL,
    entry_id text,
    created_at_unix bigint DEFAULT 0 NOT NULL,
    expires_at_unix bigint,
    binding_kind text DEFAULT 'tenant'::text NOT NULL,
    tenant_id text,
    scope text DEFAULT 'tenant_base'::text NOT NULL,
    identity_domain text DEFAULT 'tenant'::text NOT NULL,
    product_id text,
    tenant_product_id text,
    mfa_verified boolean DEFAULT false NOT NULL,
    CONSTRAINT forge_sessions_binding_check CHECK ((((binding_kind = 'tenant'::text) AND (tenant_id IS NOT NULL) AND (tenant_id <> ''::text)) OR ((binding_kind = 'global'::text) AND (tenant_id IS NULL)))),
    CONSTRAINT forge_sessions_scope_check CHECK ((scope = ANY (ARRAY['control'::text, 'tenant_base'::text, 'product'::text]))),
    CONSTRAINT forge_sessions_identity_domain_check CHECK ((identity_domain = ANY (ARRAY['deployment'::text, 'tenant'::text]))),
    CONSTRAINT forge_sessions_shell_check CHECK ((((scope = 'control'::text) AND (identity_domain = 'deployment'::text) AND (binding_kind = 'global'::text) AND (product_id IS NULL) AND (tenant_product_id IS NULL)) OR ((scope = 'tenant_base'::text) AND (identity_domain = 'tenant'::text) AND (binding_kind = 'tenant'::text) AND (product_id IS NULL) AND (tenant_product_id IS NULL)) OR ((scope = 'product'::text) AND (identity_domain = 'tenant'::text) AND (binding_kind = 'tenant'::text) AND (product_id IS NOT NULL) AND (product_id <> ''::text) AND (tenant_product_id IS NOT NULL) AND (tenant_product_id <> ''::text))))
);

CREATE TABLE public.forge_user_tenants (
    user_id text NOT NULL,
    scope text DEFAULT 'tenant'::text NOT NULL,
    tenant_id text,
    role_ids jsonb DEFAULT '[]'::jsonb NOT NULL,
    dept_id text,
    permissions jsonb DEFAULT '[]'::jsonb NOT NULL,
    status text DEFAULT 'active'::text NOT NULL,
    created_at_unix_ms bigint NOT NULL,
    CONSTRAINT forge_user_tenants_scope_check CHECK ((scope = ANY (ARRAY['deployment'::text, 'tenant'::text]))),
    CONSTRAINT forge_user_tenants_scope_tenant_check CHECK ((((scope = 'tenant'::text) AND (tenant_id IS NOT NULL) AND (tenant_id <> ''::text)) OR ((scope = 'deployment'::text) AND (tenant_id IS NULL)))),
    CONSTRAINT forge_user_tenants_status_check CHECK ((status = ANY (ARRAY['active'::text, 'disabled'::text])))
);

CREATE TABLE public.forge_users (
    id text NOT NULL,
    username text NOT NULL,
    email text,
    password text NOT NULL,
    status integer NOT NULL,
    permissions jsonb NOT NULL,
    perm_version bigint NOT NULL,
    deleted boolean DEFAULT false NOT NULL,
    attrs jsonb DEFAULT '{}'::jsonb NOT NULL,
    allowed_entries jsonb DEFAULT '[]'::jsonb NOT NULL,
    locale text DEFAULT 'zh-CN'::text NOT NULL,
    is_super_admin boolean DEFAULT false NOT NULL
);

-- Runtime bootstrap mirror (drift guard). Production authority is this
-- migration; the bootstrap copies that `ensure_schema()` executes live in
-- `crates/runtime/forge-admin-runtime/src/pg_audit.rs::AUDIT_ARCHIVE_SCHEMA_SQL`
-- and `crates/runtime/forge-events/src/webhook_pg.rs::WEBHOOK_SCHEMA_SQL`.
-- Each crate's `schema_parity` test fails when these statements drift, so keep
-- the column list, column order, defaults and indexes verbatim (only the
-- `public.` qualification is migration-specific).
CREATE TABLE public.forge_audit_archive (
    id text PRIMARY KEY,
    at_unix bigint NOT NULL,
    data_scope text NOT NULL DEFAULT 'tenant',
    tenant_id text,
    actor_user_id text,
    resource_id text NOT NULL,
    record_id text,
    action text NOT NULL,
    before jsonb,
    after jsonb,
    created_at timestamptz NOT NULL DEFAULT now()
);

CREATE INDEX forge_audit_archive_created_idx
    ON public.forge_audit_archive (created_at DESC);

CREATE TABLE public.forge_webhook_deliveries (
    id text PRIMARY KEY,
    endpoint text NOT NULL,
    payload text NOT NULL,
    attempts integer NOT NULL DEFAULT 0,
    next_attempt_unix bigint NOT NULL DEFAULT 0,
    state text NOT NULL DEFAULT 'pending'
);

CREATE INDEX forge_webhook_due_idx
    ON public.forge_webhook_deliveries (state, next_attempt_unix);

ALTER TABLE ONLY public.agent_run
    ADD CONSTRAINT agent_run_idempotency_key_key UNIQUE (idempotency_key);

ALTER TABLE ONLY public.agent_run
    ADD CONSTRAINT agent_run_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.agent_run_step
    ADD CONSTRAINT agent_run_step_pkey PRIMARY KEY (run_id, step);

ALTER TABLE ONLY public.forge_audit
    ADD CONSTRAINT forge_audit_pkey PRIMARY KEY (id);

CREATE UNIQUE INDEX forge_users_email_uniq ON public.forge_users USING btree (email) WHERE (email IS NOT NULL);
CREATE INDEX forge_audit_tenant_idx ON public.forge_audit USING btree (tenant_id)
    WHERE tenant_id IS NOT NULL;

ALTER TABLE ONLY public.forge_captchas
    ADD CONSTRAINT forge_captchas_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.forge_depts
    ADD CONSTRAINT forge_depts_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.forge_tenants
    ADD CONSTRAINT forge_tenants_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.forge_dict_items
    ADD CONSTRAINT forge_dict_items_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.forge_dict_types
    ADD CONSTRAINT forge_dict_types_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.forge_file_upload_intents
    ADD CONSTRAINT forge_file_upload_intents_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.forge_files
    ADD CONSTRAINT forge_files_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.forge_idempotency_keys
    ADD CONSTRAINT forge_idempotency_keys_pkey PRIMARY KEY (key);

ALTER TABLE ONLY public.forge_job_runs
    ADD CONSTRAINT forge_job_runs_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.forge_job_schedules
    ADD CONSTRAINT forge_job_schedules_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.forge_jobs_dead
    ADD CONSTRAINT forge_jobs_dead_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.forge_jobs
    ADD CONSTRAINT forge_jobs_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.forge_login_attempts
    ADD CONSTRAINT forge_login_attempts_pkey PRIMARY KEY (key);

ALTER TABLE ONLY public.forge_login_logs
    ADD CONSTRAINT forge_login_logs_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.forge_menus
    ADD CONSTRAINT forge_menus_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.forge_notifications
    ADD CONSTRAINT forge_notifications_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.forge_outbox
    ADD CONSTRAINT forge_outbox_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.forge_roles
    ADD CONSTRAINT forge_roles_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.forge_saved_views
    ADD CONSTRAINT forge_saved_views_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.forge_seed_history
    ADD CONSTRAINT forge_seed_history_pkey PRIMARY KEY (seed_id);

ALTER TABLE ONLY public.forge_sessions
    ADD CONSTRAINT forge_sessions_pkey PRIMARY KEY (session_id);

ALTER TABLE ONLY public.forge_users
    ADD CONSTRAINT forge_users_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.forge_users
    ADD CONSTRAINT forge_users_username_key UNIQUE (username);

ALTER TABLE ONLY public.agent_run_step
    ADD CONSTRAINT agent_run_step_run_id_fkey FOREIGN KEY (run_id) REFERENCES public.agent_run(id) ON DELETE CASCADE;

ALTER TABLE ONLY public.forge_sessions
    ADD CONSTRAINT forge_sessions_user_id_fkey FOREIGN KEY (user_id) REFERENCES public.forge_users(id) ON DELETE CASCADE;

ALTER TABLE ONLY public.forge_user_tenants
    ADD CONSTRAINT forge_user_tenants_user_id_fkey FOREIGN KEY (user_id) REFERENCES public.forge_users(id) ON DELETE CASCADE;

ALTER TABLE ONLY public.forge_user_tenants
    ADD CONSTRAINT forge_user_tenants_tenant_id_fkey FOREIGN KEY (tenant_id) REFERENCES public.forge_tenants(id) ON DELETE CASCADE;

ALTER TABLE ONLY public.forge_roles
    ADD CONSTRAINT forge_roles_tenant_id_fkey FOREIGN KEY (tenant_id) REFERENCES public.forge_tenants(id) ON DELETE CASCADE;

ALTER TABLE ONLY public.forge_depts
    ADD CONSTRAINT forge_depts_tenant_id_fkey FOREIGN KEY (tenant_id) REFERENCES public.forge_tenants(id) ON DELETE CASCADE;

ALTER TABLE ONLY public.forge_dict_types
    ADD CONSTRAINT forge_dict_types_tenant_id_fkey FOREIGN KEY (tenant_id) REFERENCES public.forge_tenants(id) ON DELETE CASCADE;

ALTER TABLE ONLY public.forge_dict_items
    ADD CONSTRAINT forge_dict_items_tenant_id_fkey FOREIGN KEY (tenant_id) REFERENCES public.forge_tenants(id) ON DELETE CASCADE;

CREATE INDEX forge_audit_action_created_idx ON public.forge_audit USING btree (action, created_at DESC);

CREATE INDEX forge_audit_actor_created_idx ON public.forge_audit USING btree (actor_user_id, created_at DESC);

CREATE INDEX forge_audit_created_idx ON public.forge_audit USING btree (created_at DESC);

CREATE INDEX forge_audit_record_created_idx ON public.forge_audit USING btree (record_id, created_at DESC);

CREATE INDEX forge_audit_resource_created_idx ON public.forge_audit USING btree (resource_id, created_at DESC);

CREATE INDEX forge_audit_scope_tenant_idx ON public.forge_audit USING btree (data_scope, tenant_id, created_at DESC);

CREATE INDEX forge_captchas_expires_idx ON public.forge_captchas USING btree (expires_at);

CREATE INDEX forge_depts_tenant_idx ON public.forge_depts USING btree (tenant_id);

CREATE UNIQUE INDEX forge_depts_tenant_name_uidx ON public.forge_depts USING btree (tenant_id, name) WHERE (data_scope = 'tenant'::text);

CREATE UNIQUE INDEX forge_depts_deployment_name_uidx ON public.forge_depts USING btree (name) WHERE (data_scope = 'deployment'::text);

CREATE INDEX forge_dict_items_type_idx ON public.forge_dict_items USING btree (type_code);

CREATE UNIQUE INDEX forge_dict_types_tenant_code_uidx ON public.forge_dict_types USING btree (tenant_id, code) WHERE (data_scope = 'tenant'::text);

CREATE UNIQUE INDEX forge_dict_types_deployment_code_uidx ON public.forge_dict_types USING btree (code) WHERE (data_scope = 'deployment'::text);

CREATE UNIQUE INDEX forge_dict_items_tenant_value_uidx ON public.forge_dict_items USING btree (tenant_id, type_code, value) WHERE (data_scope = 'tenant'::text);

CREATE UNIQUE INDEX forge_dict_items_deployment_value_uidx ON public.forge_dict_items USING btree (type_code, value) WHERE (data_scope = 'deployment'::text);

CREATE INDEX forge_file_upload_intents_cleanup_idx ON public.forge_file_upload_intents USING btree (expires_at_unix, cleanup_attempted_at_unix) WHERE (completed_at_unix IS NULL);

CREATE INDEX forge_file_upload_intents_owner_idx ON public.forge_file_upload_intents USING btree (uploaded_by, expires_at_unix);

CREATE INDEX forge_file_upload_intents_phase_idx ON public.forge_file_upload_intents USING btree (phase, expires_at_unix);

CREATE INDEX forge_file_upload_intents_tenant_idx ON public.forge_file_upload_intents USING btree (tenant_id, expires_at_unix);

CREATE INDEX forge_files_created_idx ON public.forge_files USING btree (created_at_unix DESC);

CREATE INDEX forge_files_owner_created_idx ON public.forge_files USING btree (uploaded_by, created_at_unix DESC) WHERE (deleted_at_unix IS NULL);

CREATE INDEX forge_files_tenant_created_idx ON public.forge_files USING btree (tenant_id, created_at_unix DESC) WHERE (deleted_at_unix IS NULL);

CREATE INDEX forge_job_runs_finished_idx ON public.forge_job_runs USING btree (finished_at) WHERE (finished_at IS NOT NULL);

CREATE INDEX forge_job_runs_job_id_idx ON public.forge_job_runs USING btree (job_id);

CREATE INDEX forge_job_runs_status_started_idx ON public.forge_job_runs USING btree (status, started_at DESC);

CREATE INDEX forge_job_runs_tenant_started_idx ON public.forge_job_runs USING btree (tenant_id, started_at DESC);

CREATE INDEX forge_job_schedules_due_idx ON public.forge_job_schedules USING btree (next_fire_at) WHERE enabled;

CREATE INDEX forge_jobs_claim_priority_idx ON public.forge_jobs USING btree (priority DESC, available_at, created_at) WHERE (status = 'pending'::text);

CREATE INDEX forge_jobs_tenant_status_idx ON public.forge_jobs USING btree (tenant_scope, tenant_id, status);

CREATE UNIQUE INDEX forge_jobs_unique_pending_idx ON public.forge_jobs USING btree (unique_key) WHERE ((status = ANY (ARRAY['pending'::text, 'running'::text])) AND (unique_key IS NOT NULL));

CREATE INDEX forge_jobs_dead_tenant_idx ON public.forge_jobs_dead USING btree (tenant_scope, tenant_id, failed_at DESC);

CREATE INDEX forge_login_logs_created_idx ON public.forge_login_logs USING btree (created_at DESC);

CREATE INDEX forge_user_tenants_tenant_idx ON public.forge_user_tenants USING btree (tenant_id);

CREATE UNIQUE INDEX forge_user_tenants_domain_key ON public.forge_user_tenants USING btree (user_id, scope, tenant_id) NULLS NOT DISTINCT;

CREATE INDEX forge_sessions_tenant_idx ON public.forge_sessions USING btree (tenant_id) WHERE (tenant_id IS NOT NULL);

CREATE UNIQUE INDEX forge_menus_enabled_path_uidx ON public.forge_menus USING btree (path) WHERE (enabled AND (path IS NOT NULL));

CREATE INDEX forge_notifications_campaign_idx ON public.forge_notifications USING btree (campaign_id);

CREATE INDEX forge_notifications_category_idx ON public.forge_notifications USING btree (user_id, category, created_at DESC);

CREATE INDEX forge_notifications_recipient_seq_idx ON public.forge_notifications USING btree (recipient_kind, user_id, seq);

CREATE INDEX forge_notifications_recipient_unread_idx ON public.forge_notifications USING btree (recipient_kind, user_id, read_at, created_at DESC);

CREATE INDEX forge_notifications_user_idx ON public.forge_notifications USING btree (user_id, created_at DESC);

CREATE INDEX forge_notifications_tenant_idx ON public.forge_notifications USING btree (tenant_id, created_at DESC);

CREATE INDEX forge_outbox_claim_expire_idx ON public.forge_outbox USING btree (claim_expires_at) WHERE (status = 'claimed'::text);

CREATE INDEX forge_outbox_claim_idx ON public.forge_outbox USING btree (created_at) WHERE (status = 'pending'::text);

CREATE INDEX forge_roles_menu_ids_gin ON public.forge_roles USING gin (menu_ids);

CREATE INDEX forge_roles_tenant_idx ON public.forge_roles USING btree (tenant_id);

CREATE UNIQUE INDEX forge_roles_domain_name_key ON public.forge_roles USING btree (scope, tenant_id, name) NULLS NOT DISTINCT;


CREATE INDEX forge_saved_views_resource_idx ON public.forge_saved_views USING btree (resource_id, name);

CREATE INDEX forge_sessions_user_idx ON public.forge_sessions USING btree (user_id);
