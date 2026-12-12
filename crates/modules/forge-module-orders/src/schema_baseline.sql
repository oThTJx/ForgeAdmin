CREATE TABLE public.orders (
    id text NOT NULL,
    title text NOT NULL,
    qty integer DEFAULT 0 NOT NULL,
    owner_id text,
    site text,
    dept_id text,
    deleted boolean DEFAULT false NOT NULL,
    version bigint DEFAULT 1 NOT NULL,
    tenant_id text,
    status text DEFAULT 'draft'::text NOT NULL,
    amount_minor bigint,
    currency text DEFAULT 'CNY'::text NOT NULL,
    CONSTRAINT orders_amount_positive CHECK (((amount_minor IS NULL) OR (amount_minor > 0))),
    CONSTRAINT orders_currency_check CHECK ((currency ~ '^[A-Z]{3}$'::text)),
    CONSTRAINT orders_status_check CHECK ((status = ANY (ARRAY['draft'::text, 'paid'::text, 'cancelled'::text])))
);

CREATE TABLE public.orders_status_history (
    id text NOT NULL,
    order_id text NOT NULL,
    from_status text,
    to_status text NOT NULL,
    actor_user_id text,
    reason text DEFAULT ''::text NOT NULL,
    created_at timestamp with time zone DEFAULT now() NOT NULL
);

ALTER TABLE ONLY public.orders
    ADD CONSTRAINT orders_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.orders_status_history
    ADD CONSTRAINT orders_status_history_pkey PRIMARY KEY (id);

CREATE INDEX idx_orders_status_history_order ON public.orders_status_history USING btree (order_id, created_at DESC);
