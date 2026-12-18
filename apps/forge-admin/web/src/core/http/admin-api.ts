import type { AdminApiClient } from "@/core/http/client";
import { buildListQueryString } from "@/core/query/filters";
import type {
  AuditRow,
  BatchDeleteResult,
  DashboardStats,
  FileRow,
  ImportResult,
  JobEnvelope,
  JobRun,
  JobsSnapshot,
  ListEnvelope,
  LoginLogRow,
  MonitorSnapshot,
  NotificationRow,
  SessionRow,
} from "@/core/platform/types";
import type {
  ApplyResponse,
  PaymentApplicationInput,
  PaymentApplicationRow,
  PaymentAttemptDetail,
  PaymentAttemptRow,
  PaymentBindingInput,
  PaymentBindingRow,
  PaymentMerchantInput,
  PaymentMerchantRow,
  PaymentMethodInput,
  PaymentMethodRow,
  PaymentNotificationRow,
  PaymentRefundRow,
  PaymentTrustKeyInput,
  PaymentTrustKeyRow,
} from "@/core/http/payment-types";
import type { CrudResource } from "@/core/resources/resource-registry";
import type {
  BoundaryUpdateBody,
  CreateUploadPolicyBody,
  PolicySettingsResponse,
  StorageCapabilities,
  UpdateUploadPolicyBody,
  UploadBoundary,
  UploadPolicy,
  UploadPolicyView,
} from "@/modules/infra/storage/types";

/** Shell-shaped client: AdminApiClient plus optional `blob` (present after package lift). */
export type AdminApiHttpClient = Pick<
  AdminApiClient,
  "get" | "post" | "put" | "patch" | "del"
> & {
  blob: (path: string, init?: Parameters<AdminApiClient["get"]>[1]) => Promise<Blob>;
};

export type AuditQuery = {
  page?: number;
  pageSize?: number;
  resource_id?: string;
  record_id?: string;
  action?: string;
  actor_user_id?: string;
};

export type AdminApi = ReturnType<typeof createAdminApi>;

export type MessagingCategoryCount = {
  category: string;
  total: number;
  unread: number;
};

export type MessagingDeliveryStats = {
  total: number;
  pending: number;
  sending?: number;
  sent: number;
  failed: number;
  skipped: number;
  uncertain?: number;
};

export type MessagingDeliveryTruth =
  | "accepted"
  | "partial"
  | "in_flight"
  | "failed";

export type MessagingCampaignDetail = {
  data: MessagingCampaignRow;
  stats: MessagingDeliveryStats;
  progress?: MessagingDeliveryStats;
  truth?: MessagingDeliveryTruth;
};

export type MessagingChannelCapability = {
  configured: boolean;
  driver?: string;
  reason?: string | null;
  supports_transactional?: boolean;
  supports_marketing?: boolean;
};

export type MessagingChannelCapabilities = {
  in_app: MessagingChannelCapability;
  email: MessagingChannelCapability;
  sms: MessagingChannelCapability;
};

export type MessagingCampaignRow = {
  id: string;
  title: string;
  body: string;
  level: string;
  link?: string | null;
  category?: string;
  locale?: string;
  status: string;
  audience_kind: string;
  audience_json?: { ids?: string[] };
  channels_json?: string[];
  sms_template_key?: string | null;
  sms_params_json?: Record<string, string> | null;
  created_by?: string | null;
  created_at_unix: number;
  sent_at_unix?: number | null;
  stats?: MessagingDeliveryStats;
};

export type MessagingDeliveryRow = {
  id: string;
  campaign_id?: string | null;
  notification_id?: string | null;
  user_id: string;
  channel: string;
  address?: string | null;
  status: string;
  error?: string | null;
  attempts: number;
  updated_at_unix: number;
  title?: string | null;
  body?: string | null;
};

export type MessagingUserOption = {
  id: string;
  username: string;
  status?: string;
  /** Platform operators hold no tenant membership; tenant pickers filter them. */
  is_super_admin?: boolean;
};
export type MessagingRoleOption = { id: string; name: string };
export type MessagingDeptOption = {
  id: string;
  parent_id?: string | null;
  name: string;
};

/** `GET /admin/roles` row (server `RoleRecord` wire shape). */
export type AdminRoleRow = {
  id: string;
  name: string;
  menu_ids: string[];
  remark?: string | null;
  data_scope?: string;
  dept_ids?: string[];
  status?: string;
  sort?: number;
  /** Derived from a product definition: the console never edits or deletes it. */
  system?: boolean;
  created_at?: number;
  updated_at?: number;
};

/**
 * `POST|PUT /admin/roles` body. `tenant_id` / `scope` / `system` stay
 * server-owned; `product_id` is required on a deployment-domain create and is
 * ignored on edits (the row's provenance wins).
 */
export type AdminRoleWrite = {
  name: string;
  data_scope: string;
  remark: string | null;
  menu_ids: string[];
  status?: string;
  sort?: number;
  dept_ids?: string[];
};

export type RunRow = {
  id: string;
  kind: string;
  status: string;
  input?: unknown;
  current_step?: number;
  artifacts?: RunArtifactRow[];
  created_by?: string | null;
  tenant?: string | null;
  last_checkpoint?: unknown;
};

export type RunStepRow = {
  index: number;
  checkpoint?: unknown;
  status: string;
};

export type RunArtifactRow = {
  id: string;
  name: string;
  version: number;
};

/** Build the canonical list query string. */
function listQueryString(query: {
  page?: number;
  pageSize?: number;
  q?: string;
  sorters?: Array<{ field: string; order: "asc" | "desc" }>;
  filters?: Record<string, string | number | boolean | undefined | null>;
}): string {
  return buildListQueryString(query);
}

export type DataScope = "deployment" | "tenant" | "tenant_product";
export type DataScopeResolver = () => Promise<DataScope>;

export function createAdminApi(
  client: AdminApiHttpClient,
  resolveDataScope?: DataScopeResolver,
) {
  const currentScope = async (): Promise<DataScope> =>
    resolveDataScope ? resolveDataScope() : "deployment";
  return {
    dashboard: () => client.get<{ data: DashboardStats }>("/admin/dashboard"),
    monitor: () => client.get<MonitorSnapshot>("/admin/system/monitor"),
    ready: () => client.get<{ status?: string }>("/ready"),

    messagingInbox: (
      query: {
        page?: number;
        pageSize?: number;
        unreadOnly?: boolean;
        category?: string;
        q?: string;
        afterSeq?: number;
      } = {},
    ) => {
      const qs = new URLSearchParams();
      qs.set("pagination[page]", String(query.page ?? 1));
      qs.set("pagination[pageSize]", String(query.pageSize ?? 50));
      if (query.unreadOnly) qs.set("unread", "1");
      if (query.category) qs.set("category", query.category);
      if (query.q?.trim()) qs.set("q", query.q.trim());
      if (query.afterSeq != null) qs.set("after_seq", String(query.afterSeq));
      return client.get<
        ListEnvelope<NotificationRow> & {
          unread?: number;
          categories?: MessagingCategoryCount[];
        }
      >(`/admin/messaging/inbox?${qs}`);
    },
    markMessagingInboxRead: (ids: string[]) =>
      client.post<{ updated?: number }>("/admin/messaging/inbox/read", { ids }),
    markMessagingInboxUnread: (ids: string[]) =>
      client.post<{ updated?: number }>("/admin/messaging/inbox/unread", { ids }),
    deleteMessagingInbox: (ids: string[]) =>
      client.post<{ deleted?: number }>("/admin/messaging/inbox/delete", { ids }),
    clearReadMessagingInbox: () =>
      client.post<{ deleted?: number }>("/admin/messaging/inbox/clear-read"),
    assignMessagingInbox: (ids: string[], userId: string) =>
      client.post<{ updated?: number }>("/admin/messaging/inbox/assign", {
        ids,
        user_id: userId,
      }),
    markAllMessagingInboxRead: () =>
      client.post<{ updated?: number }>("/admin/messaging/inbox/read-all"),
    messagingDeliveries: (
      query: {
        page?: number;
        pageSize?: number;
        campaignId?: string;
        status?: string;
        includeAddress?: boolean;
      } = {},
    ) => {
      const qs = new URLSearchParams();
      qs.set("pagination[page]", String(query.page ?? 1));
      qs.set("pagination[pageSize]", String(query.pageSize ?? 50));
      if (query.campaignId) qs.set("campaign_id", query.campaignId);
      if (query.status) qs.set("status", query.status);
      if (query.includeAddress) qs.set("include_address", "1");
      return client.get<
        ListEnvelope<MessagingDeliveryRow> & {
          stats?: MessagingDeliveryStats;
        }
      >(`/admin/messaging/deliveries?${qs}`);
    },
    retryMessagingDeliveries: (ids: string[]) =>
      client.post<{
        data: { retried: number; failed: number; skipped: number };
        truncated?: boolean;
      }>("/admin/messaging/deliveries/retry", { ids }),
    exportMessagingDeliveries: (query: {
      campaignId?: string;
      status?: string;
      includeAddress?: boolean;
    } = {}) => {
      const qs = new URLSearchParams();
      if (query.campaignId) qs.set("campaign_id", query.campaignId);
      if (query.status) qs.set("status", query.status);
      if (query.includeAddress) qs.set("include_address", "1");
      const text = qs.toString();
      return client.blob(`/admin/messaging/deliveries/export${text ? `?${text}` : ""}`);
    },
    messagingSuppressions: (query: { page?: number; pageSize?: number } = {}) => {
      const qs = new URLSearchParams();
      qs.set("pagination[page]", String(query.page ?? 1));
      qs.set("pagination[pageSize]", String(query.pageSize ?? 50));
      return client.get<
        ListEnvelope<{
          id: string;
          channel: string;
          address: string;
          reason?: string | null;
          created_by?: string | null;
          created_at_unix: number;
        }>
      >(`/admin/messaging/suppressions?${qs}`);
    },
    addMessagingSuppression: (body: {
      channel: string;
      address: string;
      reason?: string;
    }) =>
      client.post<{
        data: {
          id: string;
          channel: string;
          address: string;
          reason?: string | null;
        };
      }>("/admin/messaging/suppressions", body),
    removeMessagingSuppression: (id: string) =>
      client.post<{ ok: boolean }>(
        `/admin/messaging/suppressions/${encodeURIComponent(id)}/delete`,
        {},
      ),
    messagingChannels: () =>
      client.get<{ data: MessagingChannelCapabilities }>("/admin/messaging/channels"),
    previewMessagingTemplate: (
      id: string,
      body: { variables?: Record<string, string> },
    ) =>
      client.post<{
        subject?: string | null;
        text: string;
        html?: string | null;
        sms_mapping?: unknown;
      }>(`/admin/messaging/templates/${encodeURIComponent(id)}/preview`, body),
    testSendMessagingTemplate: (
      id: string,
      body: { destination: string; variables?: Record<string, string> },
    ) =>
      client.post<{ ok: boolean }>(
        `/admin/messaging/templates/${encodeURIComponent(id)}/test-send`,
        body,
      ),
    messagingCampaigns: (
      query: { page?: number; pageSize?: number; status?: string; q?: string } = {},
    ) => {
      const qs = new URLSearchParams();
      qs.set("pagination[page]", String(query.page ?? 1));
      qs.set("pagination[pageSize]", String(query.pageSize ?? 50));
      if (query.status) qs.set("status", query.status);
      if (query.q?.trim()) qs.set("q", query.q.trim());
      return client.get<ListEnvelope<MessagingCampaignRow>>(
        `/admin/messaging/campaigns?${qs}`,
      );
    },
    messagingCampaign: (id: string) =>
      client.get<MessagingCampaignDetail>(
        `/admin/messaging/campaigns/${encodeURIComponent(id)}`,
      ),
    previewMessagingCampaign: (body: {
      title: string;
      body: string;
      level?: string;
      link?: string;
      category?: string;
      locale?: string;
      audience: { kind: string; ids?: string[] };
      channels?: string[];
      draft_id?: string;
      sms_template_key?: string;
      sms_params?: Record<string, string>;
    }) =>
      client.post<{ data: { count: number; sample: string[] } }>(
        "/admin/messaging/campaigns/preview",
        body,
      ),
    saveMessagingCampaignDraft: (body: {
      title: string;
      body: string;
      level?: string;
      link?: string;
      category?: string;
      locale?: string;
      audience: { kind: string; ids?: string[] };
      channels?: string[];
      draft_id?: string;
      sms_template_key?: string;
      sms_params?: Record<string, string>;
    }) =>
      client.post<{ data: { id: string; status: string } }>(
        "/admin/messaging/campaigns",
        body,
      ),
    sendMessagingCampaign: (body: {
      title: string;
      body: string;
      level?: string;
      link?: string;
      category?: string;
      locale?: string;
      audience: { kind: string; ids?: string[] };
      channels?: string[];
      draft_id?: string;
      sms_template_key?: string;
      sms_params?: Record<string, string>;
    }, idempotencyKey?: string) =>
      client.post<{ data: { id: string } }>("/admin/messaging/campaigns/send", body, {
        idempotencyKey,
      }),
    cancelMessagingCampaign: (id: string) =>
      client.post<{ ok: boolean; data: { id: string; status: string } }>(
        `/admin/messaging/campaigns/${encodeURIComponent(id)}/cancel`,
        {},
      ),
    retryMessagingCampaignFailed: (id: string) =>
      client.post<{
        data: { retried: number; failed: number; skipped: number };
        truncated?: boolean;
      }>(`/admin/messaging/campaigns/${encodeURIComponent(id)}/retry-failed`, {}),

    systemUsers: (q?: string) =>
      client.get<ListEnvelope<MessagingUserOption>>(
        `/admin/users?pagination[page]=1&pagination[pageSize]=50${q?.trim() ? `&q=${encodeURIComponent(q.trim())}` : ""}`,
      ),
    systemRoles: () =>
      client.get<{ data: MessagingRoleOption[]; total: number }>("/admin/roles?pagination[page]=1&pagination[pageSize]=200"),
    systemDepts: () =>
      client.get<{ data: MessagingDeptOption[]; total: number }>("/admin/depts?pagination[page]=1&pagination[pageSize]=100"),

    sessions: (tenantId?: string) =>
      client.get<{ data: SessionRow[] }>(
        tenantId
          ? `/admin/sessions?tenant_id=${encodeURIComponent(tenantId)}`
          : "/admin/sessions",
      ),
    kickSession: (id: string) =>
      client.del<{ ok: boolean }>(`/admin/sessions/${encodeURIComponent(id)}`),

    loginLogs: (
      query: { page?: number; pageSize?: number; q?: string; tenant_id?: string } = {},
    ) => {
      const base = listQueryString(query);
      const tenant = query.tenant_id
        ? `${base ? "&" : "?"}tenant_id=${encodeURIComponent(query.tenant_id)}`
        : "";
      return client.get<ListEnvelope<LoginLogRow>>(
        `/admin/login-logs${base}${tenant}`,
      );
    },

    audit: (query: AuditQuery = {}) => {
      const qs = new URLSearchParams();
      if (query.page != null) qs.set("pagination[page]", String(query.page));
      if (query.pageSize != null) qs.set("pagination[pageSize]", String(query.pageSize));
      if (query.resource_id) qs.set("resource_id", query.resource_id);
      if (query.record_id) qs.set("record_id", query.record_id);
      if (query.action) qs.set("action", query.action);
      if (query.actor_user_id) qs.set("actor_user_id", query.actor_user_id);
      const text = qs.toString();
      return client.get<{ data: AuditRow[]; total: number; page?: number; pageSize?: number }>(
        `/admin/audit${text ? `?${text}` : ""}`,
      );
    },
    auditExport: (query: AuditQuery & { format?: "csv" | "json" } = {}) => {
      const qs = new URLSearchParams();
      qs.set("format", query.format ?? "csv");
      if (query.resource_id) qs.set("resource_id", query.resource_id);
      if (query.record_id) qs.set("record_id", query.record_id);
      if (query.action) qs.set("action", query.action);
      if (query.actor_user_id) qs.set("actor_user_id", query.actor_user_id);
      return client.blob(`/admin/audit/export?${qs.toString()}`);
    },

    jobs: () => client.get<{ data: JobsSnapshot }>("/admin/jobs"),
    jobRuns: (query?: {
      status?: string;
      name?: string;
      job_id?: string;
      page?: number;
      pageSize?: number;
    }) => {
      const qs = new URLSearchParams();
      if (query?.status) qs.set("status", query.status);
      if (query?.name) qs.set("name", query.name);
      if (query?.job_id) qs.set("job_id", query.job_id);
      if (query?.page != null) qs.set("pagination[page]", String(query.page));
      if (query?.pageSize != null) qs.set("pagination[pageSize]", String(query.pageSize));
      const suffix = qs.toString() ? `?${qs}` : "";
      return client.get<{ data: { total: number; items: JobRun[] } }>(
        `/admin/jobs/runs${suffix}`,
      );
    },
    jobRun: (id: string) =>
      client.get<{ data: JobRun }>(`/admin/jobs/runs/${encodeURIComponent(id)}`),
    enqueueJob: (name: string, payload: unknown = {}) =>
      client.post<{ data: JobEnvelope }>("/admin/jobs", { name, payload }),
    createSchedule: (body: {
      job: string;
      cron: string;
      payload?: unknown;
      enabled?: boolean;
      timezone?: string;
    }) => client.post<{ data: unknown }>("/admin/job-schedules", body),
    updateSchedule: (
      id: string,
      body: {
        job: string;
        cron: string;
        payload?: unknown;
        enabled?: boolean;
        timezone?: string;
      },
    ) => client.put<{ data: unknown }>(`/admin/job-schedules/${encodeURIComponent(id)}`, body),
    deleteSchedule: (id: string) =>
      client.del<{ ok: boolean }>(`/admin/job-schedules/${encodeURIComponent(id)}`),
    pauseSchedule: (id: string) =>
      client.post<{ data: unknown }>(`/admin/job-schedules/${encodeURIComponent(id)}/pause`),
    resumeSchedule: (id: string) =>
      client.post<{ data: unknown }>(`/admin/job-schedules/${encodeURIComponent(id)}/resume`),
    runScheduleNow: (id: string) =>
      client.post<{ data: JobEnvelope }>(
        `/admin/job-schedules/${encodeURIComponent(id)}/run-now`,
      ),
    previewSchedule: (body: { cron: string; timezone?: string; from_unix?: number }) =>
      client.post<{ data: { next_run_unix?: number | null } }>(
        "/admin/job-schedules/preview",
        body,
      ),
    requeueDead: (id: string) =>
      client.post<{ data: JobEnvelope }>(`/admin/jobs/dead/${encodeURIComponent(id)}/requeue`),
    discardDead: (id: string) =>
      client.del<{ ok: boolean }>(`/admin/jobs/dead/${encodeURIComponent(id)}`),
    purgeDeadLetters: (olderThanSecs?: number) =>
      client.post<{ ok: boolean; purged: number }>("/admin/jobs/dead/purge", {
        older_than_secs: olderThanSecs,
      }),

    files: (query?: { page?: number; pageSize?: number; q?: string }) => {
      const qs = new URLSearchParams();
      if (query?.page != null) qs.set("pagination[page]", String(query.page));
      if (query?.pageSize != null) {
        qs.set("pagination[pageSize]", String(query.pageSize));
      }
      if (query?.q) qs.set("q", query.q);
      const suffix = qs.toString() ? `?${qs}` : "";
      return client.get<{
        data: FileRow[];
        total: number;
        page?: number;
        pageSize?: number;
        usage_bytes?: number;
        quota_bytes?: number;
      }>(`/admin/files${suffix}`);
    },
    fileCapabilities: () => client.get<StorageCapabilities>("/admin/files/capabilities"),
    createUploadUrl: (body: {
      filename: string;
      content_type: string;
      expected_size: number;
      expected_sha256?: string;
    }) =>
      client.post<{
        intent_id: string;
        delivery: "direct" | "api_proxy";
        url: string;
        method?: string;
        key: string;
        expires_at: number;
        headers: Record<string, string>;
      }>("/admin/files/upload-url", body),
    completeUpload: (intentId: string) =>
      client.post<{ data: FileRow }>(
        `/admin/files/${encodeURIComponent(intentId)}/complete`,
      ),
    reaperFiles: () => client.post<{ ok: boolean; purged: number }>("/admin/files/reaper"),
    downloadFile: (id: string) => client.blob(`/admin/files/${encodeURIComponent(id)}/download`),
    deleteFile: (id: string) => client.del<{ ok: boolean }>(`/admin/files/${encodeURIComponent(id)}`),
    storagePolicies: {
      settings: () =>
        client.get<{ data: PolicySettingsResponse }>("/admin/files/upload-policy-settings"),
      updateBoundary: (body: BoundaryUpdateBody) =>
        client.put<{ data: UploadBoundary }>("/admin/files/upload-boundary", body),
      create: (body: CreateUploadPolicyBody) =>
        client.post<{ data: { policy: UploadPolicy } }>("/admin/files/upload-policies", body),
      update: (key: string, body: UpdateUploadPolicyBody) =>
        client.put<{ data: { policy: UploadPolicy } }>(
          `/admin/files/upload-policies/${encodeURIComponent(key)}`,
          body,
        ),
      disable: (key: string, expectedRevision: number) =>
        client.post<{ data: { policy: UploadPolicy } }>(
          `/admin/files/upload-policies/${encodeURIComponent(key)}/disable`,
          { expected_revision: expectedRevision },
        ),
      list: () =>
        client.get<{ data: UploadPolicyView[]; formats: PolicySettingsResponse["formats"] }>(
          "/admin/files/upload-policies",
        ),
    },

    permissionCodes: () => client.get<{ data: string[] }>("/admin/permission-codes"),
    permissionTree: () =>
      client.get<{
        data: Array<{
          id: string;
          parent_id: string | null;
          menu_type: string;
          title: string;
          title_i18n?: Record<string, string> | null;
          permission?: string | null;
          sort?: number;
          enabled?: boolean;
        }>;
      }>("/admin/permission-tree"),
    access: (resource: string, action: string) =>
      client.get<{ can: boolean }>(
        `/admin/access?resource=${encodeURIComponent(resource)}&action=${encodeURIComponent(action)}`,
      ),

    integrations: {
      list: async <T>(kind?: string) => {
        const params = new URLSearchParams();
        if (kind) params.set("kind", kind);
        params.set("data_scope", await currentScope());
        return client.get<{ providers: T[]; catalog: unknown }>(
          `/admin/integrations?${params.toString()}`,
        );
      },
      get: async <T>(providerKey: string) =>
        client.get<T>(
          `/admin/integrations/${encodeURIComponent(providerKey)}?data_scope=${await currentScope()}`,
        ),
      put: async <TResult, TBody extends object>(
        providerKey: string,
        body: TBody,
      ) =>
        client.put<TResult>(
          `/admin/integrations/${encodeURIComponent(providerKey)}`,
          { ...body, data_scope: await currentScope() },
        ),
      disable: async (providerKey: string) =>
        client.post<{ ok: boolean }>(
          `/admin/integrations/${encodeURIComponent(providerKey)}/disable?data_scope=${await currentScope()}`,
        ),
      test: async (providerKey: string, body: { target?: string }) =>
        client.post<{ ok: boolean; error?: string }>(
          `/admin/integrations/${encodeURIComponent(providerKey)}/test`,
          { ...body, data_scope: await currentScope() },
        ),
      verificationPolicies: () =>
        client.get<{
          data: Array<{
            channel: "email" | "sms";
            test_mode: boolean;
            test_recipients: string[];
          }>;
        }>("/admin/integrations/verification-policies"),
      putVerificationPolicy: (
        channel: "email" | "sms",
        body: { test_mode: boolean; test_recipients: string[] },
      ) =>
        client.put<{
          data: {
            channel: "email" | "sms";
            test_mode: boolean;
            test_recipients: string[];
          };
        }>(`/admin/integrations/verification-policies/${channel}`, body),
      verificationTestMessages: () =>
        client.get<{
          data: Array<{
            id: string;
            challenge_key: string;
            channel: "email" | "sms";
            destination_masked: string;
            expires_at: number;
            created_at: number;
            revealed_at?: number | null;
            revealed_by?: string | null;
          }>;
        }>("/admin/integrations/test-messages"),
      revealVerificationTestMessage: (id: string) =>
        client.post<{ code: string }>(
          `/admin/integrations/test-messages/${encodeURIComponent(id)}/reveal`,
          {},
        ),
    },

    payment: {
      applications: async () =>
        client.get<{ data: PaymentApplicationRow[] }>(
          `/admin/integration-applications?data_scope=${await currentScope()}`,
        ),
      putApplication: async (id: string, body: PaymentApplicationInput) =>
        client.put<ApplyResponse<PaymentApplicationRow>>(
          `/admin/integration-applications/${encodeURIComponent(id)}`,
          { ...body, data_scope: await currentScope() },
        ),
      merchants: async () =>
        client.get<{ data: PaymentMerchantRow[] }>(
          `/admin/integration-merchant-credentials?data_scope=${await currentScope()}`,
        ),
      putMerchant: async (id: string, body: PaymentMerchantInput) =>
        client.put<ApplyResponse<PaymentMerchantRow>>(
          `/admin/integration-merchant-credentials/${encodeURIComponent(id)}`,
          { ...body, data_scope: await currentScope() },
        ),
      putTrustKey: (id: string, body: PaymentTrustKeyInput) =>
        client.put<ApplyResponse<PaymentTrustKeyRow>>(
          `/admin/integration-trust-keys/${encodeURIComponent(id)}`,
          body,
        ),
      trustKeys: () =>
        client.get<{ data: PaymentTrustKeyRow[] }>("/admin/integration-trust-keys"),
      bindings: async () =>
        client.get<{ data: PaymentBindingRow[] }>(
          `/admin/payment-bindings?data_scope=${await currentScope()}`,
        ),
      putBinding: async (id: string, body: PaymentBindingInput) =>
        client.put<ApplyResponse<PaymentBindingRow>>(
          `/admin/payment-bindings/${encodeURIComponent(id)}`,
          { ...body, data_scope: await currentScope() },
        ),
      methods: async () =>
        client.get<{ data: PaymentMethodRow[] }>(
          `/admin/payment-methods?data_scope=${await currentScope()}`,
        ),
      putMethod: async (id: string, body: PaymentMethodInput) =>
        client.put<ApplyResponse<PaymentMethodRow>>(
          `/admin/payment-methods/${encodeURIComponent(id)}`,
          { ...body, data_scope: await currentScope() },
        ),
      attempts: () =>
        client.get<ListEnvelope<PaymentAttemptRow>>(
          "/admin/payment-attempts?pagination[page]=1&pagination[pageSize]=100",
        ),
      attempt: (id: string) =>
        client.get<{ data: PaymentAttemptDetail }>(
          `/admin/payment-attempts/${encodeURIComponent(id)}`,
        ),
      reconcile: (id: string) =>
        client.post<{ data: PaymentAttemptDetail }>(
          `/admin/payment-attempts/${encodeURIComponent(id)}/reconcile`,
          {},
        ),
      notifications: () =>
        client.get<ListEnvelope<PaymentNotificationRow>>(
          "/admin/payment-notifications?pagination[page]=1&pagination[pageSize]=100",
        ),
      notification: (id: string) =>
        client.get<{ data: PaymentNotificationRow }>(
          `/admin/payment-notifications/${encodeURIComponent(id)}`,
        ),
      redriveNotification: (id: string) =>
        client.post<{ data: { status: string } }>(
          `/admin/payment-notifications/${encodeURIComponent(id)}/redrive`,
          {},
        ),
      refunds: () =>
        client.get<ListEnvelope<PaymentRefundRow>>(
          "/admin/payment-refunds?pagination[page]=1&pagination[pageSize]=100",
        ),
    },

    ai: {
      overview: <T>() => client.get<T>("/admin/ai/overview"),
      listPresets: <T>() => client.get<{ items: T[] }>("/admin/ai/presets"),
      listConnections: async <T>() =>
        client.get<{ items: T[] }>(
          `/admin/ai/connections?data_scope=${await currentScope()}`,
        ),
      upsertConnection: async <T extends object>(
        body: T,
        expectedVersion?: number,
      ) =>
        client.put<unknown>(
          "/admin/ai/connections",
          { ...body, data_scope: await currentScope() },
          {
            headers:
              expectedVersion != null
                ? { "if-match": `"${expectedVersion}"` }
                : undefined,
          },
        ),
      deleteConnection: async (id: string, expectedVersion?: number) =>
        client.del<{ ok: boolean }>(
          `/admin/ai/connections/${encodeURIComponent(id)}?data_scope=${await currentScope()}`,
          {
            headers:
              expectedVersion != null
                ? { "if-match": `"${expectedVersion}"` }
                : undefined,
          },
        ),
      testConnection: async <T>(id: string) =>
        client.post<T>(
          `/admin/ai/connections/${encodeURIComponent(id)}/test?data_scope=${await currentScope()}`,
        ),
      discoverConnectionModels: async <T>(id: string) =>
        client.post<T>(
          `/admin/ai/connections/${encodeURIComponent(id)}/discover-models?data_scope=${await currentScope()}`,
          {},
        ),
      listCredentials: <T>(connectionId: string) =>
        client.get<{ items: T[] }>(
          `/admin/ai/connections/${encodeURIComponent(connectionId)}/credentials`,
        ),
      upsertCredential: <T extends object>(connectionId: string, body: T) =>
        client.post<unknown>(
          `/admin/ai/connections/${encodeURIComponent(connectionId)}/credentials`,
          body,
        ),
      deleteCredential: (connectionId: string, credentialId: string) =>
        client.del<{ ok: boolean }>(
          `/admin/ai/connections/${encodeURIComponent(connectionId)}/credentials/${encodeURIComponent(credentialId)}`,
        ),
      listModels: <T>() => client.get<{ items: T[] }>("/admin/ai/models"),
      upsertModel: <T extends object>(body: T, expectedVersion?: number) =>
        client.put<unknown>("/admin/ai/models", body, {
          headers:
            expectedVersion != null
              ? { "if-match": `"${expectedVersion}"` }
              : undefined,
        }),
      deleteModel: (id: string, expectedVersion?: number) =>
        client.del<{ ok: boolean }>(`/admin/ai/models/${encodeURIComponent(id)}`, {
          headers:
            expectedVersion != null
              ? { "if-match": `"${expectedVersion}"` }
              : undefined,
        }),
      listRoutes: <T>() => client.get<{ items: T[] }>("/admin/ai/routes"),
      upsertRoute: <T extends { key: string }>(
        body: T,
        expectedVersion?: number,
      ) =>
        client.put<unknown>(
          `/admin/ai/routes/${encodeURIComponent(body.key)}`,
          body,
          {
            headers:
              expectedVersion != null
                ? { "if-match": `"${expectedVersion}"` }
                : undefined,
          },
        ),
      deleteRoute: (key: string, tenantId?: string | null) => {
        const suffix = tenantId
          ? `?tenant_id=${encodeURIComponent(tenantId)}`
          : "";
        return client.del<{ ok: boolean }>(
          `/admin/ai/routes/${encodeURIComponent(key)}${suffix}`,
        );
      },
      resolveRoute: <T>(key: string, body: object) =>
        client.post<T>(`/admin/ai/routes/${encodeURIComponent(key)}/resolve`, body),
      listRateLimitPolicies: <T>() =>
        client.get<{ items: T[] }>("/admin/ai/rate-limit-policies"),
      upsertRateLimitPolicy: <T extends object>(body: T) =>
        client.post<unknown>("/admin/ai/rate-limit-policies", body),
      deleteRateLimitPolicy: (id: string) =>
        client.del<{ ok: boolean }>(
          `/admin/ai/rate-limit-policies/${encodeURIComponent(id)}`,
        ),
      listBudgetPolicies: <T>() =>
        client.get<{ items: T[] }>("/admin/ai/budget-policies"),
      upsertBudgetPolicy: <T extends object>(body: T) =>
        client.post<unknown>("/admin/ai/budget-policies", body),
      deleteBudgetPolicy: (id: string) =>
        client.del<{ ok: boolean }>(
          `/admin/ai/budget-policies/${encodeURIComponent(id)}`,
        ),
      listBudgetStatus: <T>() =>
        client.get<{ items: T[] }>("/admin/ai/budget-status"),
      listBudgetAlerts: <T>() =>
        client.get<{ items: T[] }>("/admin/ai/budget-alerts"),
      listPrompts: <T>() => client.get<{ items: T[] }>("/admin/ai/prompts"),
      upsertPrompt: <T extends object>(body: T) =>
        client.post<unknown>("/admin/ai/prompts", body),
      deletePrompt: (key: string) =>
        client.del<{ ok: boolean }>(
          `/admin/ai/prompts/${encodeURIComponent(key)}`,
        ),
      publishPrompt: (key: string, version: string) =>
        client.post<{ ok: boolean }>(
          `/admin/ai/prompts/${encodeURIComponent(key)}/versions/${encodeURIComponent(version)}/publish`,
        ),
      listInvocations: <T>(filter: {
        route?: string;
        tenant_id?: string;
        status?: string;
        operation?: string;
        from?: string;
        to?: string;
        page?: number;
        pageSize?: number;
      } = {}) => {
        const qs = new URLSearchParams();
        if (filter.route) qs.set("route", filter.route);
        if (filter.tenant_id) qs.set("tenant_id", filter.tenant_id);
        if (filter.status) qs.set("status", filter.status);
        if (filter.operation) qs.set("operation", filter.operation);
        if (filter.from) qs.set("from", filter.from);
        if (filter.to) qs.set("to", filter.to);
        if (filter.page != null) qs.set("pagination[page]", String(filter.page));
        if (filter.pageSize != null) {
          qs.set("pagination[pageSize]", String(filter.pageSize));
        }
        const text = qs.toString();
        return client.get<T>(`/admin/ai/invocations${text ? `?${text}` : ""}`);
      },
      listUsage: <T>(filter: {
        route?: string;
        tenant_id?: string;
        group_by?: string;
        from?: string;
        to?: string;
      } = {}) => {
        const qs = new URLSearchParams();
        if (filter.route) qs.set("route", filter.route);
        if (filter.tenant_id) qs.set("tenant_id", filter.tenant_id);
        if (filter.group_by) qs.set("group_by", filter.group_by);
        if (filter.from) qs.set("from", filter.from);
        if (filter.to) qs.set("to", filter.to);
        const text = qs.toString();
        return client.get<T>(`/admin/ai/usage${text ? `?${text}` : ""}`);
      },
    },

    members: {
      list: <T>(query?: {
        page?: number;
        pageSize?: number;
        q?: string;
        filters?: Record<string, string | number | boolean | undefined | null>;
      }) => {
        const base = listQueryString(query ?? {});
        const status = query?.filters?.status;
        const suffix = status
          ? `${base ? "&" : "?"}status=${encodeURIComponent(String(status))}`
          : "";
        return client.get<{ data: T[]; total: number }>(
          `/admin/members${base}${suffix}`,
        );
      },
      get: <T>(id: string) =>
        client.get<{ data: T }>(`/admin/members/${encodeURIComponent(id)}`),
      enable: <T>(id: string) =>
        client.post<{ data: T }>(`/admin/members/${encodeURIComponent(id)}/enable`),
      disable: <T>(id: string) =>
        client.post<{ data: T; sessions_revoked?: number }>(
          `/admin/members/${encodeURIComponent(id)}/disable`,
        ),
      revokeSessions: (id: string) =>
        client.post<{ ok: boolean; sessions_revoked?: number }>(
          `/admin/members/${encodeURIComponent(id)}/revoke-sessions`,
        ),
      setTestOnly: <T>(id: string, testOnly: boolean) =>
        client.post<{ data: T }>(
          `/admin/members/${encodeURIComponent(id)}/test-only`,
          { test_only: testOnly },
        ),
    },

    assistant: {
      listConversations: (query?: { pageSize?: number; before?: number }) => {
        const params = new URLSearchParams();
        if (query?.pageSize != null) {
          params.set("pagination[pageSize]", String(query.pageSize));
        }
        if (query?.before != null) params.set("before", String(query.before));
        const qs = params.toString();
        return client.get<{
          items: Array<{
            conversation_id: string;
            summary: string;
            updated_at_unix: number;
            message_count: number;
            active_run_id: string | null;
            active_run_status: string | null;
          }>;
          next_before: number | null;
        }>(`/admin/assistant/conversations${qs ? `?${qs}` : ""}`);
      },
      renameConversation: (conversationId: string, summary: string) =>
        client.patch<{ ok: boolean }>(
          `/admin/assistant/conversations/${encodeURIComponent(conversationId)}`,
          { summary },
        ),
      deleteConversation: (conversationId: string) =>
        client.del<{ ok: boolean }>(
          `/admin/assistant/conversations/${encodeURIComponent(conversationId)}`,
        ),
      startTurn: (
        conversationId: string,
        body: {
          message: string;
          context?: {
            route: string;
            resource_id?: string | null;
            record_id?: string | null;
            filters?: Record<string, string>;
            selection?: string | null;
          };
        },
      ) =>
        client.post<{
          conversation_id: string;
          run_id: string;
          status: string;
        }>(
          `/admin/assistant/conversations/${encodeURIComponent(conversationId)}/turns`,
          body,
        ),
      regenerateConversation: (conversationId: string) =>
        client.post<{
          conversation_id: string;
          run_id: string;
          status: string;
        }>(
          `/admin/assistant/conversations/${encodeURIComponent(conversationId)}/regenerate`,
          {},
        ),
      getConversation: (conversationId: string) =>
        client.get<{
          conversation_id: string;
          summary: string;
          active_run_id: string | null;
          active_run_status: string | null;
          messages: Array<{
            message_seq: number;
            role: string;
            payload: unknown;
            run_id?: string | null;
          }>;
        }>(
          `/admin/assistant/conversations/${encodeURIComponent(conversationId)}`,
        ),
      listEvents: (runId: string, after = 0) =>
        client.get<{ events: unknown[] }>(
          `/admin/assistant/runs/${encodeURIComponent(runId)}/events?after=${after}`,
        ),
      getRun: (runId: string) =>
        client.get<{
          run_id: string;
          status: string;
          usage: { input_tokens: number; output_tokens: number } | null;
          model: string | null;
          route: string | null;
          prompt_version: string | null;
          latency_ms: number | null;
          cost_micros: number | null;
        }>(`/admin/assistant/runs/${encodeURIComponent(runId)}`),
      getFeedback: (runId: string) =>
        client.get<{
          run_id: string;
          conversation_id?: string;
          rating: 1 | -1 | null;
          comment?: string | null;
          created_at_unix?: number;
        }>(`/admin/assistant/runs/${encodeURIComponent(runId)}/feedback`),
      submitFeedback: (
        runId: string,
        body: { rating: 1 | -1; comment?: string },
      ) =>
        client.post<{
          run_id: string;
          conversation_id: string;
          rating: 1 | -1;
          comment: string | null;
          created_at_unix: number;
        }>(`/admin/assistant/runs/${encodeURIComponent(runId)}/feedback`, body),
      approve: (
        runId: string,
        body: {
          tool_call_key: string;
          decision: "approve" | "reject";
          reason?: string;
        },
      ) =>
        client.post<{ ok: boolean }>(
          `/admin/assistant/runs/${encodeURIComponent(runId)}/approval`,
          body,
        ),
      cancel: (runId: string) =>
        client.post<{ ok: boolean }>(
          `/admin/assistant/runs/${encodeURIComponent(runId)}/cancel`,
          {},
        ),
    },

    runs: {
      list: (query?: { page?: number; pageSize?: number; status?: string }) => {
        const params = new URLSearchParams();
        if (query?.page != null) params.set("pagination[page]", String(query.page));
        if (query?.pageSize != null) {
          params.set("pagination[pageSize]", String(query.pageSize));
        }
        if (query?.status) params.set("status", query.status);
        const qs = params.toString();
        return client.get<{ data: RunRow[]; total: number }>(
          `/admin/runs${qs ? `?${qs}` : ""}`,
        );
      },
      kinds: () =>
        client.get<{ data: string[]; total: number }>("/admin/runs/kinds"),
      get: (id: string) =>
        client.get<{ data: RunRow }>(`/admin/runs/${encodeURIComponent(id)}`),
      steps: (id: string) =>
        client.get<{ data: RunStepRow[] }>(
          `/admin/runs/${encodeURIComponent(id)}/steps`,
        ),
      artifacts: (id: string) =>
        client.get<{ data: RunArtifactRow[] }>(
          `/admin/runs/${encodeURIComponent(id)}/artifacts`,
        ),
      start: (body: { kind: string; input?: unknown; dedupe_key?: string }) =>
        client.post<{ run_id: string; created: boolean }>("/admin/runs", body),
      review: (id: string, body: { decision: "approve" | "reject"; reason?: string }) =>
        client.post<{ ok: boolean; run_id: string }>(
          `/admin/runs/${encodeURIComponent(id)}/review`,
          body,
        ),
      restart: (id: string) =>
        client.post<{ ok: boolean; run_id: string }>(
          `/admin/runs/${encodeURIComponent(id)}/restart`,
        ),
    },

    kb: {
      status: () =>
        client.get<{
          enabled: boolean;
          tool: string;
          index: string;
          index_exists: boolean;
          document_count: number;
          last_rebuild_at: number | null;
          last_error: string | null;
        }>("/admin/kb/status"),
      rebuild: () =>
        client.post<{ ok: boolean; document_count: number; index: string }>(
          "/admin/kb/rebuild",
        ),
      search: (query: {
        q: string;
        audience?: "operator" | "customer";
        limit?: number;
      }) => {
        const params = new URLSearchParams();
        params.set("q", query.q);
        if (query.audience) params.set("audience", query.audience);
        if (query.limit != null) params.set("limit", String(query.limit));
        return client.get<{
          query: string;
          audience: string;
          citations: Array<{
            path: string;
            version: string;
            snippet: string;
            audience: string;
          }>;
        }>(`/admin/kb/search?${params.toString()}`);
      },
    },

    mcp: {
      tools: () =>
        client.get<{
          allowlist: string[];
          tools: Array<{ name: string; description?: string }>;
        }>("/admin/mcp/tools"),
      audit: (query?: { page?: number; pageSize?: number }) => {
        const params = new URLSearchParams();
        if (query?.page != null) params.set("pagination[page]", String(query.page));
        if (query?.pageSize != null) {
          params.set("pagination[pageSize]", String(query.pageSize));
        }
        const qs = params.toString();
        return client.get<{
          data: Array<{
            at: number;
            actor_user_id?: string | null;
            tool: string;
            resource?: string | null;
            decision: string;
            client_ip?: string | null;
          }>;
          total: number;
        }>(`/admin/mcp/audit${qs ? `?${qs}` : ""}`);
      },
    },

    /** Generic CRUD list; `filters` are exact matches unless the key ends with `_contains`. */
    listResource: (
      resource: CrudResource,
      query: {
        page?: number;
        pageSize?: number;
        q?: string;
        sorters?: Array<{ field: string; order: "asc" | "desc" }>;
        filters?: Record<string, string | number | boolean | undefined | null>;
      },
    ) =>
      client.get<ListEnvelope>(
        `${resource.listPath}${listQueryString({
          ...query,
          pageSize: query.pageSize ?? resource.pageSize,
        })}`,
      ),

    createRecord: (resource: CrudResource, body: Record<string, unknown>, idempotencyKey?: string) =>
      client.post<{ data: Record<string, unknown> }>(resource.writePath, body, { idempotencyKey }),
    updateRecord: (
      resource: CrudResource,
      id: string,
      body: Record<string, unknown>,
      idempotencyKey?: string,
    ) =>
      client.put<{ data: Record<string, unknown> }>(
        `${resource.writePath}/${encodeURIComponent(id)}`,
        body,
        { idempotencyKey },
      ),
    deleteRecord: (resource: CrudResource, id: string) =>
      client.del<{ data: unknown }>(`${resource.writePath}/${encodeURIComponent(id)}`),
    batchDelete: (resource: CrudResource, ids: string[]) =>
      client.post<BatchDeleteResult>(`${resource.writePath}/batch-delete`, { ids }),
    recycle: (resource: CrudResource) =>
      client.get<ListEnvelope>(`${resource.writePath}/recycle`),
    restore: (resource: CrudResource, id: string) =>
      client.post<{ ok: boolean }>(`${resource.writePath}/recycle/${encodeURIComponent(id)}/restore`),
    purge: (resource: CrudResource, id: string) =>
      client.del<{ ok: boolean }>(`${resource.writePath}/recycle/${encodeURIComponent(id)}`),
    exportXlsx: (
      resource: CrudResource,
      filters: Record<string, string | number | boolean | undefined | null> = {},
      q?: string,
    ) => client.blob(`${resource.writePath}/export.xlsx${listQueryString({ filters, q })}`),
    importXlsx: (resource: CrudResource, contentBase64: string) =>
      client.post<ImportResult>(`${resource.writePath}/import`, {
        content_base64: contentBase64,
      }),
    resetPassword: (resource: CrudResource, id: string, password: string) => {
      if (!resource.resetPasswordPath) throw new Error("password reset not supported");
      return client.post<{ ok: boolean }>(resource.resetPasswordPath(id), { password });
    },
    recordAction: (
      resource: CrudResource,
      id: string,
      action: string,
      body: Record<string, unknown> = {},
      idempotencyKey?: string,
    ) =>
      client.post<{ data?: Record<string, unknown> }>(
        `${resource.writePath}/${encodeURIComponent(id)}/actions/${encodeURIComponent(action)}`,
        body,
        { idempotencyKey },
      ),
  };
}

export function auditRowsToCsv(rows: AuditRow[]): string {
  const header = ["id", "at", "resource_id", "action", "record_id", "actor_user_id"];
  const escape = (value: unknown) => `"${String(value ?? "").replace(/"/g, '""')}"`;
  const lines = rows.map((row) =>
    [row.id, row.at, row.resource_id, row.action, row.record_id, row.actor_user_id]
      .map(escape)
      .join(","),
  );
  return [header.join(","), ...lines].join("\n");
}
