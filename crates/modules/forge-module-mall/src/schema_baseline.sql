CREATE TABLE public.mall_order (
    id text NOT NULL,
    buyer_id text NOT NULL,
    total_cents bigint NOT NULL,
    accrual_id text,
    status text DEFAULT 'open'::text NOT NULL,
    deleted boolean DEFAULT false NOT NULL,
    version integer DEFAULT 1 NOT NULL,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT mall_order_status_check CHECK ((status = ANY (ARRAY['open'::text, 'cancelled'::text])))
);

ALTER TABLE ONLY public.mall_order
    ADD CONSTRAINT mall_order_pkey PRIMARY KEY (id);
