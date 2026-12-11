export type StorageFormatId =
  | "jpeg"
  | "png"
  | "webp"
  | "gif"
  | "pdf"
  | "txt"
  | "csv"
  | "json"
  | "docx"
  | "xlsx"
  | "pptx"
  | "zip";

export type StorageFormatKind = "image" | "document" | "archive" | "text";

export type StorageLocalizedName = {
  "zh-CN": string;
  "en-US": string;
};

export type StorageFormat = {
  id: StorageFormatId | string;
  kind: StorageFormatKind | string;
  name: StorageLocalizedName;
  content_type: string;
  extensions: string[];
  image: boolean;
};

export type UploadPolicyOverrides = {
  max_file_bytes?: number | null;
  allowed_formats?: StorageFormatId[] | string[] | null;
  min_image_width?: number | null;
  min_image_height?: number | null;
  max_image_width?: number | null;
  max_image_height?: number | null;
  max_image_pixels?: number | null;
};

export type UploadBoundary = {
  revision: number;
  max_file_bytes: number;
  allowed_formats: Array<StorageFormatId | string>;
  max_image_width: number;
  max_image_height: number;
  max_image_pixels: number;
  quota_bytes_per_owner: number;
  upload_intent_ttl_secs: number;
  updated_at_unix: number;
  updated_by: string;
};

export type UploadPolicy = {
  key: string;
  name_zh: string;
  name_en: string;
  description_zh: string;
  description_en: string;
  enabled: boolean;
  built_in: boolean;
  revision: number;
  overrides: UploadPolicyOverrides;
  updated_at_unix: number;
  updated_by: string;
};

export type EffectiveUploadPolicy = {
  policy_key: string;
  boundary_revision: number;
  policy_revision: number;
  max_file_bytes: number;
  allowed_formats: Array<StorageFormatId | string>;
  min_image_width?: number | null;
  min_image_height?: number | null;
  max_image_width: number;
  max_image_height: number;
  max_image_pixels: number;
  quota_bytes_per_owner: number;
  upload_intent_ttl_secs: number;
};

export type UploadPolicyView = {
  policy: UploadPolicy;
  effective: EffectiveUploadPolicy | null;
  validation_error?: string | null;
};

export type PolicySettingsResponse = {
  boundary: UploadBoundary;
  policies: UploadPolicyView[];
  formats: StorageFormat[];
  actions: {
    can_manage: boolean;
  };
};

export type UploadDelivery = "direct" | "api_proxy";

export type StorageCapabilities = {
  upload_mode: UploadDelivery;
  provider?: string;
  backend_fingerprint?: string;
  quota_bytes_per_owner: number;
  default_policy: EffectiveUploadPolicy;
  format_catalog: StorageFormat[];
};

export type BoundaryUpdateBody = {
  expected_revision: number;
  max_file_bytes: number;
  allowed_formats: Array<StorageFormatId | string>;
  max_image_width: number;
  max_image_height: number;
  max_image_pixels: number;
  quota_bytes_per_owner: number;
  upload_intent_ttl_secs: number;
};

export type CreateUploadPolicyBody = {
  key: string;
  name_zh: string;
  name_en: string;
  description_zh: string;
  description_en: string;
  enabled: boolean;
  overrides?: UploadPolicyOverrides;
};

export type UpdateUploadPolicyBody = {
  expected_revision: number;
  name_zh: string;
  name_en: string;
  description_zh: string;
  description_en: string;
  enabled: boolean;
  overrides?: UploadPolicyOverrides;
};

export type StorageFileRow = {
  id: string;
  name: string;
  size: number;
  content_type?: string | null;
  uploaded_by?: string | null;
  created_at_unix?: number;
  format?: StorageFormatId | string | null;
  policy_key?: string | null;
  policy_revision?: number | null;
  image_width?: number | null;
  image_height?: number | null;
  image_pixels?: number | null;
};
