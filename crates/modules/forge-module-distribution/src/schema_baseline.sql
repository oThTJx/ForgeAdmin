CREATE TABLE public.distribution_accrual (
    id text NOT NULL,
    idempotency_key text NOT NULL,
    order_id text NOT NULL,
    total_cents bigint NOT NULL,
    commission_bps integer NOT NULL,
    buyer_id text,
    created_at timestamp with time zone DEFAULT now() NOT NULL
);

ALTER TABLE ONLY public.distribution_accrual
    ADD CONSTRAINT distribution_accrual_idempotency_key_key UNIQUE (idempotency_key);

ALTER TABLE ONLY public.distribution_accrual
    ADD CONSTRAINT distribution_accrual_pkey PRIMARY KEY (id);
