CREATE TABLE public.forge_storage_upload_boundary (
    id smallint NOT NULL,
    revision bigint NOT NULL,
    max_file_bytes bigint NOT NULL,
    allowed_formats jsonb NOT NULL,
    max_image_width integer NOT NULL,
    max_image_height integer NOT NULL,
    max_image_pixels bigint NOT NULL,
    quota_bytes_per_owner bigint NOT NULL,
    upload_intent_ttl_secs bigint NOT NULL,
    updated_at_unix bigint NOT NULL,
    updated_by text NOT NULL,
    CONSTRAINT forge_storage_upload_boundary_allowed_formats_check CHECK ((jsonb_array_length(allowed_formats) > 0)),
    CONSTRAINT forge_storage_upload_boundary_id_check CHECK ((id = 1)),
    CONSTRAINT forge_storage_upload_boundary_max_file_bytes_check CHECK ((max_file_bytes > 0)),
    CONSTRAINT forge_storage_upload_boundary_max_image_height_check CHECK ((max_image_height > 0)),
    CONSTRAINT forge_storage_upload_boundary_max_image_pixels_check CHECK ((max_image_pixels > 0)),
    CONSTRAINT forge_storage_upload_boundary_max_image_width_check CHECK ((max_image_width > 0)),
    CONSTRAINT forge_storage_upload_boundary_quota_bytes_per_owner_check CHECK ((quota_bytes_per_owner >= 0)),
    CONSTRAINT forge_storage_upload_boundary_revision_check CHECK ((revision > 0)),
    CONSTRAINT forge_storage_upload_boundary_updated_at_unix_check CHECK ((updated_at_unix >= 0)),
    CONSTRAINT forge_storage_upload_boundary_upload_intent_ttl_secs_check CHECK ((upload_intent_ttl_secs > 0))
);

CREATE TABLE public.forge_storage_upload_policies (
    key text NOT NULL,
    name_zh text NOT NULL,
    name_en text NOT NULL,
    description_zh text NOT NULL,
    description_en text NOT NULL,
    enabled boolean NOT NULL,
    built_in boolean NOT NULL,
    revision bigint NOT NULL,
    overrides jsonb NOT NULL,
    updated_at_unix bigint NOT NULL,
    updated_by text NOT NULL,
    CONSTRAINT forge_storage_upload_policies_revision_check CHECK ((revision > 0)),
    CONSTRAINT forge_storage_upload_policies_updated_at_unix_check CHECK ((updated_at_unix >= 0))
);

ALTER TABLE ONLY public.forge_storage_upload_boundary
    ADD CONSTRAINT forge_storage_upload_boundary_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.forge_storage_upload_policies
    ADD CONSTRAINT forge_storage_upload_policies_pkey PRIMARY KEY (key);
