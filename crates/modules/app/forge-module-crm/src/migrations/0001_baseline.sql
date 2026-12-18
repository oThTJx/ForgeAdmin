CREATE TABLE public.crm_activities (
    tenant_product_id text DEFAULT NULLIF(current_setting('app.tenant_product_id', true), '') NOT NULL,
    id text NOT NULL,
    customer_id text,
    opportunity_id text,
    kind text DEFAULT 'call'::text NOT NULL,
    subject text NOT NULL,
    due_at text,
    owner_id text,
    tenant_id text,
    deleted boolean DEFAULT false NOT NULL,
    version bigint DEFAULT 1 NOT NULL
);

CREATE TABLE public.crm_contacts (
    tenant_product_id text DEFAULT NULLIF(current_setting('app.tenant_product_id', true), '') NOT NULL,
    id text NOT NULL,
    customer_id text NOT NULL,
    name text NOT NULL,
    phone text,
    email text,
    deleted boolean DEFAULT false NOT NULL,
    version bigint DEFAULT 1 NOT NULL,
    owner_id text,
    dept_id text,
    tenant_id text
);

CREATE TABLE public.crm_customers (
    tenant_product_id text DEFAULT NULLIF(current_setting('app.tenant_product_id', true), '') NOT NULL,
    id text NOT NULL,
    name text NOT NULL,
    industry text,
    owner_id text,
    dept_id text,
    tenant_id text,
    status text DEFAULT 'active'::text NOT NULL,
    deleted boolean DEFAULT false NOT NULL,
    version bigint DEFAULT 1 NOT NULL
);

CREATE TABLE public.crm_opportunities (
    tenant_product_id text DEFAULT NULLIF(current_setting('app.tenant_product_id', true), '') NOT NULL,
    id text NOT NULL,
    customer_id text NOT NULL,
    title text NOT NULL,
    amount bigint DEFAULT 0 NOT NULL,
    stage text DEFAULT 'qualify'::text NOT NULL,
    owner_id text,
    dept_id text,
    tenant_id text,
    deleted boolean DEFAULT false NOT NULL,
    version bigint DEFAULT 1 NOT NULL
);

CREATE TABLE public.crm_products (
    tenant_product_id text DEFAULT NULLIF(current_setting('app.tenant_product_id', true), '') NOT NULL,
    id text NOT NULL,
    sku text NOT NULL,
    name text NOT NULL,
    price bigint DEFAULT 0 NOT NULL,
    unit text DEFAULT 'ea'::text NOT NULL,
    deleted boolean DEFAULT false NOT NULL,
    version bigint DEFAULT 1 NOT NULL,
    owner_id text,
    dept_id text,
    tenant_id text
);

ALTER TABLE ONLY public.crm_activities
    ADD CONSTRAINT crm_activities_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.crm_contacts
    ADD CONSTRAINT crm_contacts_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.crm_customers
    ADD CONSTRAINT crm_customers_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.crm_opportunities
    ADD CONSTRAINT crm_opportunities_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.crm_products
    ADD CONSTRAINT crm_products_pkey PRIMARY KEY (id);

CREATE INDEX crm_contacts_customer_idx ON public.crm_contacts USING btree (customer_id);

CREATE INDEX crm_opportunities_customer_idx ON public.crm_opportunities USING btree (customer_id);

CREATE INDEX crm_customers_tenant_idx ON public.crm_customers USING btree (tenant_id);

CREATE INDEX crm_contacts_tenant_idx ON public.crm_contacts USING btree (tenant_id);

CREATE INDEX crm_opportunities_tenant_idx ON public.crm_opportunities USING btree (tenant_id);

CREATE INDEX crm_activities_tenant_idx ON public.crm_activities USING btree (tenant_id);

CREATE INDEX crm_products_tenant_idx ON public.crm_products USING btree (tenant_id);

-- SKU uniqueness is per logical tenant; COALESCE keeps single-tenant mode unique too.
CREATE UNIQUE INDEX crm_products_tenant_sku_uidx
    ON public.crm_products USING btree (COALESCE(tenant_id, 'default'::text), tenant_product_id, sku)
    WHERE (deleted = false);

-- TenantProduct instance scope indexes (2026-12-18)
CREATE INDEX crm_activities_tenant_product_idx ON public.crm_activities USING btree (tenant_product_id);
CREATE INDEX crm_contacts_tenant_product_idx ON public.crm_contacts USING btree (tenant_product_id);
CREATE INDEX crm_customers_tenant_product_idx ON public.crm_customers USING btree (tenant_product_id);
CREATE INDEX crm_opportunities_tenant_product_idx ON public.crm_opportunities USING btree (tenant_product_id);
CREATE INDEX crm_products_tenant_product_idx ON public.crm_products USING btree (tenant_product_id);
