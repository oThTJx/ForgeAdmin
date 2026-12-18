-- Content baseline: pages, banners, announcements share one kind-tagged table.

CREATE TABLE public.cms_content (
    tenant_product_id text DEFAULT NULLIF(current_setting('app.tenant_product_id', true), '') NOT NULL,
    id text NOT NULL,
    kind text NOT NULL,
    slug text NOT NULL,
    title text NOT NULL,
    body text,
    image_url text,
    link_url text,
    sort integer DEFAULT 0 NOT NULL,
    status text DEFAULT 'draft'::text NOT NULL,
    starts_at_unix_ms bigint DEFAULT 0 NOT NULL,
    ends_at_unix_ms bigint DEFAULT 0 NOT NULL,
    tenant_id text,
    version bigint DEFAULT 1 NOT NULL,
    created_at_unix_ms bigint DEFAULT 0 NOT NULL,
    updated_at_unix_ms bigint DEFAULT 0 NOT NULL,
    CONSTRAINT cms_content_kind_check CHECK ((kind = ANY (ARRAY['page'::text, 'banner'::text, 'announcement'::text]))),
    CONSTRAINT cms_content_status_check CHECK ((status = ANY (ARRAY['draft'::text, 'published'::text, 'archived'::text])))
);

ALTER TABLE ONLY public.cms_content
    ADD CONSTRAINT cms_content_pkey PRIMARY KEY (id);

CREATE UNIQUE INDEX cms_content_tenant_kind_slug_uniq
    ON public.cms_content USING btree (tenant_product_id, kind, slug);
CREATE INDEX cms_content_kind_status_idx ON public.cms_content USING btree (kind, status, sort, created_at_unix_ms DESC);
CREATE INDEX cms_content_tenant_idx ON public.cms_content USING btree (tenant_id);

-- TenantProduct instance scope indexes (2026-12-18)
CREATE INDEX cms_content_tenant_product_idx ON public.cms_content USING btree (tenant_product_id);
