/** Domain types used by Forge Admin shells. */

export type Locale = "zh-CN" | "en-US";

export const LOCALES: readonly Locale[] = ["zh-CN", "en-US"] as const;

export function isLocale(value: unknown): value is Locale {
  return value === "zh-CN" || value === "en-US";
}

export type {
  MenuNode,
  MenuTreeNode,
  MenuType,
  MenuWrite,
} from "@/core/menu/model";
export type { MenuItem, NavNode } from "@/core/menu/runtime";

/** Host `FORGE_TENANT_MODE` as projected on `/auth/me`. */
export type TenantMode = "single" | "multi";

/** Session tenant authority projected on `/auth/me` (ADR-031). */
export type TenantBinding =
  | { kind: "tenant"; tenant_id: string }
  | { kind: "global" };

/** `GET /auth/me` plus session-derived fields. */
export type Identity = {
  id?: string;
  username?: string;
  status?: "active" | "disabled" | string;
  permissions?: string[];
  perm_version?: number;
  attrs?: Record<string, string>;
  /** Deployment tenancy flag from the host (not a user attribute). */
  tenant_mode?: TenantMode;
  /** Platform operator flag (not inferred from `*` alone once seeds land). */
  is_super_admin?: boolean;
  /** Identity domain: tenant membership vs deployment console. */
  domain?: "tenant" | "platform";
  /** Triple-shell session scope (control / tenant_base / product). */
  scope?: "control" | "tenant_base" | "product" | string;
  /** Deployment vs tenant membership domain on the session. */
  identity_domain?: "deployment" | "tenant" | string;
  /** Bound session product; null/absent until the user selects one. */
  product_id?: string | null;
  /** Stable TenantProduct instance id bound to a product-shell session. */
  tenant_product_id?: string | null;
  /** Support impersonation carried by this session. */
  impersonating?: boolean;
  impersonation?: {
    actor_user_id: string;
    reason: string;
    ticket: string;
    read_only: boolean;
    expires_at_unix: number;
  } | null;
  products?: ProductOption[];
  product_selection_required?: boolean;
  /** When true, only me / change-password / logout are allowed. */
  must_change_password?: boolean;
  /** Bound tenant for this session. */
  tenant_binding?: TenantBinding;
  /**
   * Flat tenant id if a projection still emits it. Never a cache/scope
   * authority — use `tenant_binding` (see `session-scope.ts`).
   */
  tenant_id?: string | null;
  tenant_name?: string | null;
  memberships?: Array<{
    tenant_id: string;
    name?: string | null;
    tenant_name?: string;
    status?: string;
    role_ids?: string[];
    dept_id?: string | null;
  }>;
  allowed_entries?: string[];
  locale?: string;
  role_ids?: string[];
  dept_id?: string | null;
  display_name?: string;
  roles?: string[];
  entry?: string;
  [key: string]: unknown;
};

export type LoginVars = {
  username: string;
  password: string;
  entry?: string;
  captcha_id?: string;
  captcha_code?: string;
  /** Explicit tenant after picker, or platform operator override. */
  tenant_id?: string;
  /** Platform operators may request Global binding. */
  global?: boolean;
};

export type LoginTenantOption = {
  id: string;
  name: string;
};

export type ProductOption = {
  id: string;
  /** Stable TenantProduct instance id for this tenant + product. */
  tenant_product_id?: string | null;
  title: string;
  title_i18n?: Record<string, string>;
  icon?: string | null;
  sort?: number;
  home_path: string;
  apps?: string[];
};

/**
 * `GET /admin/product-catalog` row. Shared by the product console and the
 * tenant console's product picker, so it lives here rather than in either
 * feature (cross-feature imports are debt).
 */
export type ProductCatalogRow = {
  id: string;
  title: string;
  title_i18n?: Record<string, string>;
  icon?: string | null;
  sort?: number;
  home_path?: string;
  apps: string[];
  features: string[];
  capability_menu_ids: string[];
  tenant_count?: number;
  role_count?: number;
};

/** `GET /admin/tenants` row: the tenant console list and its filter both read it. */
export type TenantRow = {
  id: string;
  name: string;
  status: "active" | "disabled" | "suspended" | "pending_deletion";
  description?: string | null;
  product_ids?: string[];
  /** Members holding the tenant system role of any assigned product. */
  admin_user_ids: string[];
  /** `admin_user_ids` resolved through the users directory, same order. */
  admin_usernames: string[];
  created_at: number;
  updated_at: number;
  user_count: number;
  dept_count: number;
};

export type LoginResponse = {
  token?: string;
  expires_at?: number;
  mfa_required?: boolean;
  pending_token?: string;
  factors?: string[];
  tenant_selection_required?: boolean;
  tenants?: LoginTenantOption[];
  tenant_binding?: { kind: string; tenant_id?: string | null };
  scope?: "control" | "tenant_base" | "product" | string;
  identity_domain?: "deployment" | "tenant" | string;
  tenant_id?: string | null;
  product_id?: string | null;
  tenant_product_id?: string | null;
  products?: ProductOption[];
  product_selection_required?: boolean;
  must_change_password?: boolean;
};

export type MfaChallengeVars = {
  pending_token: string;
  code?: string;
  recovery_code?: string;
};

/** Options from `POST /auth/mfa/webauthn/assert/begin`. */
export type WebAuthnAssertOptions = {
  challenge_id: string;
  challenge_b64: string;
  rp_id: string;
  origin: string;
  user_id: string;
  allow_credential_ids: string[];
};

/** Body for `POST /auth/mfa/webauthn/assert/finish` (`challenge_id` from begin). */
export type WebAuthnAssertFinish = {
  pending_token: string;
  challenge_id: string;
  challenge_b64: string;
  credential_id: string;
  sign_count: number;
  client_data_json_b64: string;
  authenticator_data_b64: string;
  signature_b64: string;
  client_origin: string;
};

export type CaptchaChallenge = {
  id: string;
  kind?: "slider";
  background_base64: string;
  piece_base64: string;
  piece_y: number;
  width: number;
  height: number;
  piece_size: number;
  expires_at?: number;
};

export type ListEnvelope<T = Record<string, unknown>> = {
  data: T[];
  total: number;
  unread?: number;
};

export type RecordEnvelope<T = Record<string, unknown>> = { data: T };

export type { ErrorEnvelope } from "@/core/http/errors";

export type NotificationRow = {
  id: string;
  user_id?: string;
  title: string;
  body: string;
  level?: "info" | "warning" | "success" | string;
  link?: string | null;
  category?: string;
  campaign_id?: string | null;
  source_module?: string | null;
  read_at_unix?: number | null;
  created_at_unix?: number;
  /** Monotonic inbox cursor for catch-up after `realtime.gap`. */
  seq?: number;
};

export type MonitorSnapshot = {
  host: {
    name?: string | null;
    os?: string | null;
    kernel?: string | null;
    arch: string;
    uptime_secs: number;
  };
  cpu: { cores: number; brand?: string | null; usage_percent: number };
  memory: { total: number; used: number; available: number };
  disks: Array<{
    name: string;
    mount: string;
    file_system: string;
    total: number;
    available: number;
  }>;
  process: { rss_bytes: number; cpu_percent: number; threads: number };
};

export type JobDefinition = {
  name: string;
  permission?: string | null;
  max_attempts: number;
  retryable: boolean;
};

export type JobSchedule = {
  id: string;
  job: string;
  cron: string;
  payload?: unknown;
  enabled: boolean;
  timezone?: string;
  next_run_unix?: number | null;
};

export type JobEnvelope = {
  id?: string;
  name?: string;
  attempt?: number;
  [key: string]: unknown;
};

export type JobRun = {
  id: string;
  job_id: string;
  name: string;
  attempt: number;
  delivery: number;
  worker_id: string;
  status: string;
  started_at: number;
  finished_at?: number | null;
  duration_ms?: number | null;
  error?: string | null;
  schedule_id?: string | null;
};

export type JobQueueBacklog = {
  pending: number;
  running: number;
  retrying: number;
  failed: number;
};

export type SchedulerFailure = {
  at_unix: number;
  schedule_id: string;
  message: string;
};

export type JobsSnapshot = {
  definitions: JobDefinition[];
  schedules: JobSchedule[];
  recent: JobEnvelope[];
  backlog?: JobQueueBacklog;
  scheduler_failures?: SchedulerFailure[];
  dead_letters: Array<{ envelope?: JobEnvelope; message?: string }>;
};

export type SessionRow = {
  id: string;
  user_id: string;
  entry_id?: string | null;
  perm_version?: number;
  created_at_unix?: number;
  expires_at_unix?: number;
};

export type LoginLogRow = {
  id: string;
  username: string;
  user_id?: string | null;
  success: boolean;
  message?: string | null;
  at_unix?: number;
  entry?: string | null;
};

export type DashboardTrendPoint = {
  day_unix: number;
  success: number;
  failed: number;
};

export type DashboardRoleCount = {
  id: string;
  name: string;
  value: number;
};

export type DashboardStats = {
  users: number;
  roles: number;
  menus: number;
  sessions: number;
  login_today: number;
  login_logs: number;
  login_trend: DashboardTrendPoint[];
  role_distribution: DashboardRoleCount[];
  recent_logins: LoginLogRow[];
};

export type AuditRow = {
  id: string;
  at?: string | number;
  actor_user_id?: string | null;
  resource_id: string;
  record_id?: string | null;
  action: string;
  before?: unknown;
  after?: unknown;
};

export type FileRow = {
  id: string;
  name: string;
  size: number;
  content_type?: string | null;
  uploaded_by?: string | null;
  created_at_unix?: number;
  format?: string | null;
  policy_key?: string | null;
  policy_revision?: number | null;
  image_width?: number | null;
  image_height?: number | null;
  image_pixels?: number | null;
};

export type ImportResult = {
  created: number;
  failed: Array<{ row: number; error: string }>;
};

export type BatchDeleteResult = {
  deleted: number;
  failed: Array<{ id: string; error: string }>;
};
