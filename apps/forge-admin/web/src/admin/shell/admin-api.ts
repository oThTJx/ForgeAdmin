import type { AdminApiClient } from "../http/client";
import { buildListQueryString } from "../query/filters";
import type {
  AuditRow,
  BatchDeleteResult,
  DashboardStats,
  FileRow,
  ImportResult,
  JobEnvelope,
  JobsSnapshot,
  ListEnvelope,
  LoginLogRow,
  MonitorSnapshot,
  NotificationRow,
  SessionRow,
} from "./types";
import type { CrudResource } from "./resources";

/** Shell-shaped client: AdminApiClient plus optional `blob` (present after package lift). */
export type AdminApiHttpClient = Pick<
  AdminApiClient,
  "get" | "post" | "put" | "patch" | "del"
> & {
  blob: (path: string, init?: Parameters<AdminApiClient["get"]>[1]) => Promise<Blob>;
};

export type AuditQuery = {
  limit?: number;
  resource_id?: string;
  record_id?: string;
  action?: string;
  actor_user_id?: string;
};

export type AdminApi = ReturnType<typeof createAdminApi>;

/** Compat list query string matching historic shell `buildListQuery` (`?_start=…`). */
function shellListQuery(query: {
  start?: number;
  limit?: number;
  q?: string;
  sort?: string;
  order?: "asc" | "desc";
  filters?: Record<string, string | number | boolean | undefined | null>;
}): string {
  return buildListQueryString(query);
}

export function createAdminApi(client: AdminApiHttpClient) {
  return {
    dashboard: () => client.get<{ data: DashboardStats }>("/admin/dashboard"),
    monitor: () => client.get<MonitorSnapshot>("/admin/system/monitor"),
    ready: () => client.get<{ status?: string }>("/ready"),

    messagingInbox: (query: { start?: number; limit?: number; unreadOnly?: boolean } = {}) => {
      const qs = new URLSearchParams();
      qs.set("_start", String(query.start ?? 0));
      qs.set("_limit", String(query.limit ?? 50));
      if (query.unreadOnly) qs.set("unread", "1");
      return client.get<ListEnvelope<NotificationRow> & { unread?: number }>(
        `/admin/messaging/inbox?${qs}`,
      );
    },
    markMessagingInboxRead: (ids: string[]) =>
      client.post<{ updated?: number }>("/admin/messaging/inbox/read", { ids }),
    markAllMessagingInboxRead: () =>
      client.post<{ updated?: number }>("/admin/messaging/inbox/read-all"),
    messagingCampaigns: (query: { start?: number; limit?: number } = {}) => {
      const qs = new URLSearchParams();
      qs.set("_start", String(query.start ?? 0));
      qs.set("_limit", String(query.limit ?? 50));
      return client.get<
        ListEnvelope<{
          id: string;
          title: string;
          body: string;
          level: string;
          status: string;
          audience_kind: string;
          created_at_unix: number;
          sent_at_unix?: number | null;
        }>
      >(`/admin/messaging/campaigns?${qs}`);
    },
    sendMessagingCampaign: (body: {
      title: string;
      body: string;
      level?: string;
      link?: string;
      audience: { kind: string; ids?: string[] };
      channels?: string[];
    }, idempotencyKey?: string) =>
      client.post<{ data: { id: string } }>("/admin/messaging/campaigns/send", body, {
        idempotencyKey,
      }),

    sessions: () => client.get<{ data: SessionRow[] }>("/admin/sessions"),
    kickSession: (id: string) =>
      client.del<{ ok: boolean }>(`/admin/sessions/${encodeURIComponent(id)}`),

    loginLogs: (query: { start?: number; limit?: number; q?: string } = {}) =>
      client.get<ListEnvelope<LoginLogRow>>(`/admin/login-logs${shellListQuery(query)}`),

    audit: (query: AuditQuery = {}) => {
      const qs = new URLSearchParams();
      if (query.limit != null) qs.set("limit", String(query.limit));
      if (query.resource_id) qs.set("resource_id", query.resource_id);
      if (query.record_id) qs.set("record_id", query.record_id);
      if (query.action) qs.set("action", query.action);
      if (query.actor_user_id) qs.set("actor_user_id", query.actor_user_id);
      const text = qs.toString();
      return client.get<{ data: AuditRow[] }>(`/admin/audit${text ? `?${text}` : ""}`);
    },

    jobs: () => client.get<{ data: JobsSnapshot }>("/admin/jobs"),
    enqueueJob: (name: string, payload: unknown = {}) =>
      client.post<{ data: JobEnvelope }>("/admin/jobs", { name, payload }),
    createSchedule: (body: { job: string; cron: string; payload?: unknown; enabled?: boolean }) =>
      client.post<{ data: unknown }>("/admin/job-schedules", body),
    updateSchedule: (
      id: string,
      body: { job: string; cron: string; payload?: unknown; enabled?: boolean },
    ) => client.put<{ data: unknown }>(`/admin/job-schedules/${encodeURIComponent(id)}`, body),
    deleteSchedule: (id: string) =>
      client.del<{ ok: boolean }>(`/admin/job-schedules/${encodeURIComponent(id)}`),
    requeueDead: (id: string) =>
      client.post<{ data: JobEnvelope }>(`/admin/jobs/dead/${encodeURIComponent(id)}/requeue`),
    discardDead: (id: string) =>
      client.del<{ ok: boolean }>(`/admin/jobs/dead/${encodeURIComponent(id)}`),

    files: () => client.get<{ data: FileRow[]; total: number }>("/admin/files"),
    uploadFile: (filename: string, contentBase64: string) =>
      client.post<{ data: FileRow }>("/admin/files", {
        filename,
        content_base64: contentBase64,
      }),
    downloadFile: (id: string) => client.blob(`/admin/files/${encodeURIComponent(id)}/download`),
    deleteFile: (id: string) => client.del<{ ok: boolean }>(`/admin/files/${encodeURIComponent(id)}`),

    permissionCodes: () => client.get<{ data: string[] }>("/admin/permission-codes"),
    access: (resource: string, action: string) =>
      client.get<{ can: boolean }>(
        `/admin/access?resource=${encodeURIComponent(resource)}&action=${encodeURIComponent(action)}`,
      ),

    integrations: {
      list: () =>
        client.get<{
          providers: Array<Record<string, unknown>>;
          catalog: unknown;
        }>("/admin/integrations"),
      get: (providerKey: string) =>
        client.get<Record<string, unknown>>(
          `/admin/integrations/${encodeURIComponent(providerKey)}`,
        ),
      put: (
        providerKey: string,
        body: {
          enabled?: boolean;
          config?: Record<string, unknown>;
          secrets?: Record<string, string | null | undefined>;
        },
      ) =>
        client.put<Record<string, unknown>>(
          `/admin/integrations/${encodeURIComponent(providerKey)}`,
          body,
        ),
      disable: (providerKey: string) =>
        client.post<{ ok: boolean }>(
          `/admin/integrations/${encodeURIComponent(providerKey)}/disable`,
        ),
      test: (providerKey: string, body: { target?: string }) =>
        client.post<{ ok: boolean; error?: string }>(
          `/admin/integrations/${encodeURIComponent(providerKey)}/test`,
          body,
        ),
    },

    ai: {
      policy: () => client.get<Record<string, unknown>>("/admin/ai/policy"),
      putProviders: (body: {
        providers: Record<
          string,
          { base_url: string; api_key_env: string; gateway_url?: string | null }
        >;
        secrets?: Record<string, string | null | undefined>;
      }) => client.put<{ ok: boolean }>("/admin/ai/providers", body),
      putModels: (body: { models: Array<Record<string, unknown>> }) =>
        client.put<{ ok: boolean }>("/admin/ai/models", body),
      putRouting: (body: {
        default: string;
        gateway_url?: string | null;
        purposes: Record<string, string>;
        fallback: Record<string, string[]>;
        limits?: { max_cost_per_run_micros: number; max_tokens_per_call: number } | null;
      }) => client.put<{ ok: boolean }>("/admin/ai/routing", body),
      resolve: (body: {
        purpose: string;
        need_tools?: boolean;
        need_json_schema?: boolean;
        need_vision?: boolean;
        min_context?: number;
      }) => client.post<Record<string, unknown>>("/admin/ai/resolve", body),
      reset: () => client.post<{ ok: boolean; source?: string }>("/admin/ai/reset"),
      testProvider: (id: string) =>
        client.post<{ ok: boolean; error?: string }>(
          `/admin/ai/providers/${encodeURIComponent(id)}/test`,
        ),
    },

    members: {
      list: (query?: { start?: number; limit?: number }) =>
        client.get<{ data: Array<Record<string, unknown>>; total: number }>(
          `/admin/members${shellListQuery(query ?? {})}`,
        ),
    },

    assistantChat: (body: {
      message: string;
      confirmation_token?: string;
      session_id?: string;
    }) =>
      client.post<
        | { kind: "message"; text: string }
        | { kind: "pending_confirmation"; token: string; tool: string }
      >("/admin/assistant/chat", body),

    /** Generic CRUD list; `filters` are exact matches unless the key ends with `_contains`. */
    listResource: (
      resource: CrudResource,
      query: {
        start?: number;
        limit?: number;
        q?: string;
        sort?: string;
        order?: "asc" | "desc";
        filters?: Record<string, string | number | boolean | undefined | null>;
      },
    ) =>
      client.get<ListEnvelope>(
        `${resource.listPath}${shellListQuery({ ...query, limit: query.limit ?? resource.pageSize })}`,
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
    ) => client.blob(`${resource.writePath}/export.xlsx${shellListQuery({ filters, q })}`),
    importXlsx: (resource: CrudResource, contentBase64: string) =>
      client.post<ImportResult>(`${resource.writePath}/import`, {
        content_base64: contentBase64,
      }),
    resetPassword: (resource: CrudResource, id: string, password: string) => {
      if (!resource.resetPasswordPath) throw new Error("password reset not supported");
      return client.post<{ ok: boolean }>(resource.resetPasswordPath(id), { password });
    },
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
