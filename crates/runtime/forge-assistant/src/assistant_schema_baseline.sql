CREATE TABLE public.assistant_effect_outbox (
    effect_id text NOT NULL,
    run_id text NOT NULL,
    scope_key text NOT NULL,
    transition_version bigint NOT NULL,
    sequence bigint NOT NULL,
    kind text NOT NULL,
    payload jsonb NOT NULL,
    status text NOT NULL,
    attempts integer DEFAULT 0 NOT NULL,
    claimed_at timestamp with time zone,
    finished_at timestamp with time zone
);

CREATE TABLE public.assistant_feedback (
    run_id text NOT NULL,
    conversation_id text NOT NULL,
    actor_user_id text NOT NULL,
    scope_key text NOT NULL,
    rating smallint NOT NULL,
    comment text,
    created_at timestamp with time zone DEFAULT now() NOT NULL
);

CREATE TABLE public.assistant_message (
    conversation_id text NOT NULL,
    scope_key text NOT NULL,
    actor_user_id text NOT NULL,
    message_seq bigint NOT NULL,
    role text NOT NULL,
    payload jsonb NOT NULL,
    run_id text,
    created_at timestamp with time zone DEFAULT now() NOT NULL
);

CREATE TABLE public.assistant_model_attempt (
    run_id text NOT NULL,
    turn integer NOT NULL,
    attempt_id text NOT NULL,
    status text NOT NULL,
    started_at timestamp with time zone NOT NULL,
    finished_at timestamp with time zone
);

CREATE TABLE public.assistant_run_control (
    run_id text NOT NULL,
    tenant_id text,
    scope_key text NOT NULL,
    actor_user_id text NOT NULL,
    cancel_requested boolean DEFAULT false NOT NULL,
    requested_at timestamp with time zone
);

CREATE TABLE public.assistant_run_event (
    run_id text NOT NULL,
    tenant_id text,
    scope_key text NOT NULL,
    actor_user_id text NOT NULL,
    conversation_id text NOT NULL,
    seq bigint NOT NULL,
    kind text NOT NULL,
    payload jsonb NOT NULL,
    created_at timestamp with time zone DEFAULT now() NOT NULL
);

CREATE TABLE public.assistant_run_lease (
    run_id text NOT NULL,
    scope_key text NOT NULL,
    owner_id text NOT NULL,
    fencing_token bigint NOT NULL,
    heartbeat_at timestamp with time zone NOT NULL,
    expires_at timestamp with time zone NOT NULL
);

CREATE TABLE public.assistant_run_seq (
    run_id text NOT NULL,
    next_seq bigint NOT NULL
);

CREATE TABLE public.assistant_run_tombstone (
    run_id text NOT NULL,
    tenant_id text,
    scope_key text NOT NULL,
    actor_user_id text NOT NULL,
    conversation_id text NOT NULL,
    terminal_status text NOT NULL,
    audit_refs jsonb DEFAULT '{}'::jsonb NOT NULL,
    deleted_at timestamp with time zone DEFAULT now() NOT NULL
);

CREATE TABLE public.assistant_thread (
    conversation_id text NOT NULL,
    actor_user_id text NOT NULL,
    tenant_id text,
    scope_key text NOT NULL,
    audience text NOT NULL,
    summary text DEFAULT ''::text NOT NULL,
    active_run_id text,
    version bigint DEFAULT 1 NOT NULL,
    updated_at timestamp with time zone DEFAULT now() NOT NULL,
    deleted_at_unix bigint
);

CREATE TABLE public.assistant_turn_dedupe (
    scope_key text NOT NULL,
    actor_user_id text NOT NULL,
    conversation_id text NOT NULL,
    client_turn_id text NOT NULL,
    run_id text NOT NULL,
    created_at timestamp with time zone DEFAULT now() NOT NULL
);

CREATE TABLE public.forge_agent_runs (
    run_id text NOT NULL,
    conversation_id text NOT NULL,
    version bigint DEFAULT 1 NOT NULL,
    status text NOT NULL,
    envelope jsonb NOT NULL,
    tenant_id text,
    scope_key text DEFAULT 'tenant:default'::text NOT NULL,
    actor_user_id text DEFAULT ''::text NOT NULL,
    updated_at timestamp with time zone DEFAULT now() NOT NULL
);

ALTER TABLE ONLY public.assistant_effect_outbox
    ADD CONSTRAINT assistant_effect_outbox_pkey PRIMARY KEY (effect_id);

ALTER TABLE ONLY public.assistant_effect_outbox
    ADD CONSTRAINT assistant_effect_outbox_run_id_transition_version_sequence_key UNIQUE (run_id, transition_version, sequence);

ALTER TABLE ONLY public.assistant_feedback
    ADD CONSTRAINT assistant_feedback_pkey PRIMARY KEY (run_id, actor_user_id);

ALTER TABLE ONLY public.assistant_message
    ADD CONSTRAINT assistant_message_pkey PRIMARY KEY (scope_key, actor_user_id, conversation_id, message_seq);

ALTER TABLE ONLY public.assistant_model_attempt
    ADD CONSTRAINT assistant_model_attempt_pkey PRIMARY KEY (run_id, attempt_id);

ALTER TABLE ONLY public.assistant_run_control
    ADD CONSTRAINT assistant_run_control_pkey PRIMARY KEY (run_id);

ALTER TABLE ONLY public.assistant_run_event
    ADD CONSTRAINT assistant_run_event_pkey PRIMARY KEY (run_id, seq);

ALTER TABLE ONLY public.assistant_run_lease
    ADD CONSTRAINT assistant_run_lease_pkey PRIMARY KEY (run_id);

ALTER TABLE ONLY public.assistant_run_seq
    ADD CONSTRAINT assistant_run_seq_pkey PRIMARY KEY (run_id);

ALTER TABLE ONLY public.assistant_run_tombstone
    ADD CONSTRAINT assistant_run_tombstone_pkey PRIMARY KEY (run_id);

ALTER TABLE ONLY public.assistant_thread
    ADD CONSTRAINT assistant_thread_pkey PRIMARY KEY (scope_key, actor_user_id, audience, conversation_id);

ALTER TABLE ONLY public.assistant_turn_dedupe
    ADD CONSTRAINT assistant_turn_dedupe_pkey PRIMARY KEY (scope_key, actor_user_id, conversation_id, client_turn_id);

ALTER TABLE ONLY public.forge_agent_runs
    ADD CONSTRAINT forge_agent_runs_pkey PRIMARY KEY (run_id);

CREATE INDEX assistant_feedback_scope_idx ON public.assistant_feedback USING btree (scope_key, created_at DESC);

CREATE INDEX assistant_thread_list_idx ON public.assistant_thread USING btree (scope_key, actor_user_id, deleted_at_unix, updated_at DESC);

CREATE INDEX forge_agent_runs_conversation_idx ON public.forge_agent_runs USING btree (conversation_id);

CREATE INDEX forge_agent_runs_scope_actor_idx ON public.forge_agent_runs USING btree (scope_key, actor_user_id, updated_at);
