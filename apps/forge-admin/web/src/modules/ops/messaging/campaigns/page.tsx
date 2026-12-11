import { PlusOutlined, ReloadOutlined } from "@ant-design/icons";
import { useIdentity } from "@/core/auth/identity";
import { type MessagingCampaignRow, type MessagingDeliveryStats, type MessagingDeptOption, type MessagingRoleOption } from "@/core/http/admin-api";
import { newIdempotencyKey } from "@/core/http/idempotency";
import { DIALOG_WIDTHS } from "@/core/platform/dialogs";
import { timeAgo } from "@/core/platform/format";
import { hasPermission, messagingTemplatesResource } from "@/core/resources/resource-registry";
import { adminQueryKeys } from "@/core/query/keys";
import { queryPolicy } from "@/core/query/policies";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import {
  Alert,
  App,
  Button,
  Descriptions,
  Drawer,
  Form,
  Input,
  Modal,
  Popconfirm,
  Progress,
  Select,
  Space,
  Statistic,
  Table,
  Tag,
} from "antd";
import { useCallback, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { AdminPage } from "@/ui/AdminPage";
import { AdminState } from "@/ui/AdminState";
import { adminApi } from "@/runtime/forge-client";
import { ListSurfacePending } from "@/ui/list-surface";
import { tableLoading } from "@/runtime/table-loading";
import { useAsyncResource } from "@/runtime/use-async-resource";
import { useTabs } from "@/runtime/tab-context";
import { AudiencePickerDialog, type DeptNode, type PickerOption } from "../AudiencePicker";
import {
  channelOptions,
  type ChannelCapabilitiesView,
  type MessageIntentView,
} from "../channel-options";

const CATEGORIES = ["announce", "system", "ops", "biz", "security"] as const;

function categoryIntent(category?: string): MessageIntentView {
  return category === "announce" ? "marketing" : "transactional";
}
const STATUS_VALUES = ["draft", "queued", "sending", "sent", "failed", "cancelled"] as const;
const STATUS_COLOR: Record<string, string> = {
  draft: "default",
  queued: "processing",
  sending: "processing",
  sent: "success",
  failed: "error",
  cancelled: "warning",
};

type CampaignRow = MessagingCampaignRow;

type AudienceKind = "all" | "users" | "roles" | "depts";

type CampaignForm = {
  title: string;
  body: string;
  level?: string;
  link?: string;
  category?: string;
  locale?: string;
  audienceKind: AudienceKind;
  userIds?: string[];
  userIdsRaw?: string;
  roleIds?: string[];
  roleIdsRaw?: string;
  deptIds?: string[];
  deptIdsRaw?: string;
  channels: string[];
  smsTemplateKey?: string;
  smsParamsJson?: string;
};

type SuppressionRow = {
  id: string;
  channel: string;
  address: string;
  reason?: string | null;
};

function toDeptTree(rows: MessagingDeptOption[]): DeptNode[] {
  const map = new Map<string, DeptNode>();
  for (const row of rows) map.set(row.id, { ...row, children: [] });
  const roots: DeptNode[] = [];
  for (const node of map.values()) {
    const parent = node.parent_id ? map.get(node.parent_id) : undefined;
    if (parent && parent !== node) parent.children.push(node);
    else roots.push(node);
  }
  return roots;
}

function splitIds(raw?: string): string[] {
  return (raw ?? "")
    .split(/[\s,]+/)
    .map((value) => value.trim())
    .filter(Boolean);
}

export default function MessagingCampaignsPage() {
  const { t, i18n } = useTranslation();
  const { message, modal } = App.useApp();
  const { openTab } = useTabs();
  const queryClient = useQueryClient();
  const { data: identity } = useIdentity<{ permissions?: string[] }>();
  const permissions = identity?.permissions ?? [];
  const allowCreate =
    hasPermission(permissions, "messaging.campaign", "create") ||
    hasPermission(permissions, "messaging.campaign", "send");
  const allowSend = hasPermission(permissions, "messaging.campaign", "send");
  const canScopeAll = hasPermission(permissions, "messaging.campaign", "audience_all");
  const canScopeDept =
    canScopeAll || hasPermission(permissions, "messaging.campaign", "audience_dept");
  const audienceOptions = [
    ...(canScopeAll ? [{ value: "all", label: t("messaging.audienceAll") }] : []),
    { value: "users", label: t("messaging.audienceUsers") },
    { value: "roles", label: t("messaging.audienceRoles") },
    ...(canScopeDept ? [{ value: "depts", label: t("messaging.audienceDepts") }] : []),
  ];
  const [open, setOpen] = useState(false);
  const [submitting, setSubmitting] = useState(false);
  const [previewText, setPreviewText] = useState<string | null>(null);
  const [draftId, setDraftId] = useState<string | null>(null);
  const [detail, setDetail] = useState<CampaignRow | null>(null);
  const [statusFilter, setStatusFilter] = useState<string>("");
  const [keyword, setKeyword] = useState("");
  const [suppressOpen, setSuppressOpen] = useState(false);
  const [suppressSaving, setSuppressSaving] = useState(false);
  const [page, setPage] = useState(1);
  const [pageSize, setPageSize] = useState(20);
  const [form] = Form.useForm<CampaignForm>();
  const [suppressForm] = Form.useForm<{ channel: string; address: string; reason?: string }>();
  const idempotencyKeyRef = useRef(newIdempotencyKey());
  const audienceKind = Form.useWatch("audienceKind", form);
  const watchedCategory = Form.useWatch("category", form);
  const watchedChannels = (Form.useWatch("channels", form) as string[] | undefined) ?? [];
  const watchedField =
    audienceKind === "users" ? "userIds" : audienceKind === "roles" ? "roleIds" : "deptIds";
  const selectedAudienceIds = (Form.useWatch(watchedField, form) as string[] | undefined) ?? [];
  const [pickerOpen, setPickerOpen] = useState(false);

  const [userOptions, setUserOptions] = useState<PickerOption[]>([]);
  const [roleOptions, setRoleOptions] = useState<PickerOption[]>([]);
  const [deptTree, setDeptTree] = useState<DeptNode[]>([]);
  const [denied, setDenied] = useState({ users: false, roles: false, depts: false });

  const resource = useAsyncResource(
    ["messaging", "campaigns", page, pageSize, statusFilter, keyword],
    useCallback(
      () =>
        adminApi.messagingCampaigns({
          start: (page - 1) * pageSize,
          limit: pageSize,
          status: statusFilter || undefined,
          q: keyword || undefined,
        }),
      [keyword, page, pageSize, statusFilter],
    ),
    { data: [] as CampaignRow[], total: 0 },
    { onError: (text) => message.error(text) },
  );
  const rows = resource.data.data ?? [];
  const total = resource.data.total ?? 0;
  const hasRows = rows.length > 0;
  const channelsQuery = useQuery({
    queryKey: adminQueryKeys.messaging.channels(),
    queryFn: adminApi.messagingChannels,
    ...queryPolicy.reference,
  });
  const suppressionsQuery = useQuery({
    queryKey: adminQueryKeys.messaging.suppressions(),
    queryFn: () => adminApi.messagingSuppressions({ start: 0, limit: 50 }),
    ...queryPolicy.reference,
  });
  const campaignIntent = categoryIntent(watchedCategory);
  const smsTemplatesQuery = useQuery({
    queryKey: ["messaging", "sms-templates", campaignIntent],
    enabled: open && watchedChannels.includes("sms"),
    queryFn: async () => {
      const res = await adminApi.listResource(messagingTemplatesResource, {
        start: 0,
        limit: 200,
        filters: {
          channel: "sms",
          intent: campaignIntent,
          enabled: true,
        },
      });
      return (res.data ?? []).filter((row) => {
        const mapping = row.sms_mapping;
        if (mapping == null || mapping === "") return false;
        if (campaignIntent !== "marketing") return true;
        if (typeof mapping === "string") {
          try {
            const parsed = JSON.parse(mapping) as { opt_out?: unknown };
            return parsed.opt_out != null;
          } catch {
            return false;
          }
        }
        if (typeof mapping === "object" && !Array.isArray(mapping)) {
          return (mapping as { opt_out?: unknown }).opt_out != null;
        }
        return false;
      });
    },
    ...queryPolicy.reference,
  });
  const smsTemplateOptions = useMemo(
    () =>
      (smsTemplatesQuery.data ?? []).map((row) => {
        const key = String(row.template_key ?? row.id ?? "");
        return { value: key, label: key };
      }).filter((option) => option.value),
    [smsTemplatesQuery.data],
  );
  const channelCaps = channelsQuery.data?.data as ChannelCapabilitiesView | undefined;
  const channelSelectOptions = useMemo(() => {
    if (!channelCaps) {
      return [
        {
          value: "in_app",
          label: t("messaging.channelValues.in_app"),
          disabled: false,
        },
      ];
    }
    return channelOptions(channelCaps, categoryIntent(watchedCategory)).map((option) => ({
      value: option.value,
      disabled: option.disabled,
      label: option.reason
        ? t("messaging.channelDisabledReason", {
            label: t(option.labelKey),
            reason: option.reason,
          })
        : t(option.labelKey),
    }));
  }, [channelCaps, t, watchedCategory]);
  const channelDisabledHints = useMemo(
    () =>
      channelSelectOptions
        .filter((option) => option.disabled)
        .map((option) => option.label),
    [channelSelectOptions],
  );
  const suppressions = (suppressionsQuery.data?.data ?? []) as SuppressionRow[];
  const refreshSuppressions = useCallback(async () => {
    await queryClient.invalidateQueries({
      queryKey: adminQueryKeys.messaging.suppressions(),
    });
  }, [queryClient]);
  const refreshCampaignOptions = useCallback(() => {
    void queryClient.invalidateQueries({
      queryKey: ["admin", "messaging", "campaign-options"],
    });
  }, [queryClient]);
  const audienceLabels = useMemo(() => {
    const map = new Map<string, string>();
    for (const option of userOptions) map.set(option.value, option.label);
    for (const option of roleOptions) map.set(option.value, option.label);
    const walk = (nodes: DeptNode[]) => {
      for (const node of nodes) {
        map.set(node.id, node.name);
        walk(node.children);
      }
    };
    walk(deptTree);
    return map;
  }, [deptTree, roleOptions, userOptions]);

  const loadAudienceOptions = useCallback(async () => {
    adminApi
      .systemUsers("")
      .then((res) =>
        setUserOptions(
          (res.data ?? []).map((user) => ({ value: user.id, label: user.username })),
        ),
      )
      .catch(() => setDenied((prev) => ({ ...prev, users: true })));
    adminApi
      .systemRoles()
      .then((res) =>
        setRoleOptions(
          (res.data ?? []).map((role: MessagingRoleOption) => ({
            value: role.id,
            label: role.name,
          })),
        ),
      )
      .catch(() => setDenied((prev) => ({ ...prev, roles: true })));
    adminApi
      .systemDepts()
      .then((res) => setDeptTree(toDeptTree(res.data ?? [])))
      .catch(() => setDenied((prev) => ({ ...prev, depts: true })));
  }, []);

  const searchUsers = useCallback(async (term: string) => {
    try {
      const res = await adminApi.systemUsers(term);
      setUserOptions(
        (res.data ?? []).map((user) => ({ value: user.id, label: user.username })),
      );
    } catch {
      setDenied((prev) => ({ ...prev, users: true }));
    }
  }, []);

  const addSuppression = async () => {
    const values = await suppressForm.validateFields();
    setSuppressSaving(true);
    try {
      await adminApi.addMessagingSuppression({
        channel: values.channel,
        address: values.address,
        reason: values.reason || undefined,
      });
      message.success(t("messaging.suppressionAdded"));
      setSuppressOpen(false);
      suppressForm.resetFields();
      await refreshSuppressions();
    } catch (error) {
      message.error((error as Error).message);
    } finally {
      setSuppressSaving(false);
    }
  };

  const removeSuppression = async (id: string) => {
    try {
      await adminApi.removeMessagingSuppression(id);
      message.success(t("messaging.suppressionRemoved"));
      await refreshSuppressions();
    } catch (error) {
      message.error((error as Error).message);
    }
  };

  const openComposer = (row?: CampaignRow) => {
    form.resetFields();
    idempotencyKeyRef.current = newIdempotencyKey();
    setPreviewText(null);
    setDraftId(row?.id ?? null);
    if (row) {
      const kind = (["all", "users", "roles", "depts"] as const).includes(
        row.audience_kind as AudienceKind,
      )
        ? (row.audience_kind as AudienceKind)
        : "all";
      const ids = row.audience_json?.ids ?? [];
      form.setFieldsValue({
        title: row.title,
        body: row.body,
        level: row.level || "info",
        link: row.link ?? undefined,
        category: row.category || "announce",
        locale: row.locale || "zh",
        audienceKind: kind,
        userIds: kind === "users" ? ids : undefined,
        userIdsRaw: kind === "users" ? ids.join(",") : undefined,
        roleIds: kind === "roles" ? ids : undefined,
        roleIdsRaw: kind === "roles" ? ids.join(",") : undefined,
        deptIds: kind === "depts" ? ids : undefined,
        deptIdsRaw: kind === "depts" ? ids.join(",") : undefined,
        channels: row.channels_json?.length ? row.channels_json : ["in_app"],
        smsTemplateKey: row.sms_template_key ?? undefined,
        smsParamsJson: row.sms_params_json
          ? JSON.stringify(row.sms_params_json, null, 2)
          : '{\n  "content": ""\n}',
      });
    } else {
      form.setFieldsValue({
        level: "info",
        category: "announce",
        locale: "zh",
        audienceKind: canScopeAll ? "all" : "users",
        channels: ["in_app"],
        smsTemplateKey: "notification.broadcast",
        smsParamsJson: '{\n  "content": ""\n}',
      });
    }
    setOpen(true);
    void loadAudienceOptions();
  };

  const resolveAudience = (values: CampaignForm) => {
    switch (values.audienceKind) {
      case "users":
        return {
          kind: "users" as const,
          ids: denied.users ? splitIds(values.userIdsRaw) : (values.userIds ?? []),
        };
      case "roles":
        return {
          kind: "roles" as const,
          ids: denied.roles ? splitIds(values.roleIdsRaw) : (values.roleIds ?? []),
        };
      case "depts":
        return {
          kind: "depts" as const,
          ids: denied.depts ? splitIds(values.deptIdsRaw) : (values.deptIds ?? []),
        };
      default:
        return { kind: "all" as const, ids: [] as string[] };
    }
  };

  const audiencePayload = (values: CampaignForm) => {
    const audience = resolveAudience(values);
    return audience.kind === "all"
      ? { kind: "all" as const }
      : { kind: audience.kind, ids: audience.ids };
  };

  const validateAudience = (kind: AudienceKind, ids: string[]) => {
    if (kind !== "all" && ids.length === 0) {
      message.error(t("messaging.audienceRequired"));
      return false;
    }
    return true;
  };

  const parseSmsParams = (raw?: string): Record<string, string> | undefined => {
    if (!raw?.trim()) return undefined;
    const parsed = JSON.parse(raw) as unknown;
    if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) {
      throw new Error(t("messaging.variablesJsonInvalid"));
    }
    const out: Record<string, string> = {};
    for (const [key, value] of Object.entries(parsed as Record<string, unknown>)) {
      out[key] = String(value ?? "");
    }
    return out;
  };

  const baseBody = (values: CampaignForm) => {
    const channels = values.channels?.length ? values.channels : ["in_app"];
    const smsSelected = channels.includes("sms");
    return {
      title: values.title,
      body: values.body,
      level: values.level || "info",
      link: values.link || undefined,
      category: values.category || "announce",
      locale: values.locale || "zh",
      channels,
      sms_template_key: smsSelected
        ? values.smsTemplateKey || undefined
        : undefined,
      sms_params: smsSelected ? parseSmsParams(values.smsParamsJson) : undefined,
    };
  };

  const preview = async () => {
    const values = await form.validateFields();
    const audience = resolveAudience(values);
    if (!validateAudience(audience.kind, audience.ids)) return;
    try {
      const res = await adminApi.previewMessagingCampaign({
        ...baseBody(values),
        audience: audiencePayload(values),
        draft_id: draftId ?? undefined,
      });
      const sample = (res.data?.sample ?? []).join(", ") || "—";
      setPreviewText(
        t("messaging.previewResult", {
          count: res.data?.count ?? 0,
          sample,
        }),
      );
    } catch (error) {
      message.error((error as Error).message);
    }
  };

  const saveDraft = async () => {
    const values = await form.validateFields();
    const audience = resolveAudience(values);
    if (!validateAudience(audience.kind, audience.ids)) return;
    setSubmitting(true);
    try {
      const res = await adminApi.saveMessagingCampaignDraft({
        ...baseBody(values),
        audience: audiencePayload(values),
        draft_id: draftId ?? undefined,
      });
      setDraftId(res.data?.id ?? null);
      message.success(t("messaging.draftSaved"));
      refreshCampaignOptions();
      await resource.reload();
    } catch (error) {
      message.error((error as Error).message);
    } finally {
      setSubmitting(false);
    }
  };

  const audienceLabel = (audience: { kind: string; ids: string[] }) => {
    switch (audience.kind) {
      case "users":
        return t("messaging.audienceUsersCount", { count: audience.ids.length });
      case "roles":
        return t("messaging.audienceRolesCount", { count: audience.ids.length });
      case "depts":
        return t("messaging.audienceDeptsCount", { count: audience.ids.length });
      default:
        return t("messaging.audienceAll");
    }
  };

  const send = async () => {
    const values = await form.validateFields();
    const audience = resolveAudience(values);
    if (!validateAudience(audience.kind, audience.ids)) return;
    const label = audienceLabel(audience);

    modal.confirm({
      title: t("messaging.confirmTitle"),
      content: (
        <div className="fa-campaign-confirm">
          <p>{t("messaging.confirmBody", { audience: label })}</p>
          {previewText ? <p className="fa-muted">{previewText}</p> : null}
          <strong>{values.title}</strong>
          <p className="fa-muted">{values.body}</p>
        </div>
      ),
      okText: t("messaging.confirmSend"),
      cancelText: t("common.cancel"),
      okButtonProps: { danger: audience.kind === "all" },
      onOk: async () => {
        setSubmitting(true);
        try {
          await adminApi.sendMessagingCampaign(
            {
              ...baseBody(values),
              audience: audiencePayload(values),
              draft_id: draftId ?? undefined,
            },
            idempotencyKeyRef.current,
          );
          message.success(t("messaging.accepted"));
          setOpen(false);
          form.resetFields();
          setDraftId(null);
          setPreviewText(null);
          refreshCampaignOptions();
          await resource.reload();
        } catch (error) {
          message.error((error as Error).message);
          throw error;
        } finally {
          setSubmitting(false);
        }
      },
    });
  };

  const cancelCampaign = (row: CampaignRow) => {
    modal.confirm({
      title: t("messaging.cancelCampaign"),
      content: row.title,
      okText: t("messaging.cancelCampaign"),
      cancelText: t("common.cancel"),
      okButtonProps: { danger: true },
      onOk: async () => {
        try {
          await adminApi.cancelMessagingCampaign(row.id);
          message.success(t("messaging.cancelled"));
          if (detail?.id === row.id) setDetail(null);
          refreshCampaignOptions();
          await resource.reload();
        } catch (error) {
          message.error((error as Error).message);
          throw error;
        }
      },
    });
  };

  const retryFailed = async (row: CampaignRow) => {
    try {
      const res = await adminApi.retryMessagingCampaignFailed(row.id);
      message.success(
        t("messaging.retryDone", {
          retried: res.data?.retried ?? 0,
          failed: res.data?.failed ?? 0,
          skipped: res.data?.skipped ?? 0,
        }),
      );
      if (res.truncated) message.warning(t("messaging.retryTruncated"));
      refreshCampaignOptions();
      await resource.reload({ silent: true });
      const fresh = await adminApi.messagingCampaign(row.id);
      setDetail((prev) =>
        prev && prev.id === row.id ? { ...fresh.data, stats: fresh.stats } : prev,
      );
    } catch (error) {
      message.error((error as Error).message);
    }
  };

  const openDetail = (row: CampaignRow) => {
    setDetail(row);
    adminApi
      .messagingCampaign(row.id)
      .then((res) =>
        setDetail((prev) =>
          prev && prev.id === row.id ? { ...res.data, stats: res.stats } : prev,
        ),
      )
      .catch(() => undefined);
  };

  const audienceText = (row: CampaignRow) => {
    const kind = row.audience_kind;
    const count = row.audience_json?.ids?.length ?? 0;
    if (kind === "users") return t("messaging.audienceUsersCount", { count });
    if (kind === "roles") return t("messaging.audienceRolesCount", { count });
    if (kind === "depts") return t("messaging.audienceDeptsCount", { count });
    return t("messaging.audienceAll");
  };

  const progress = (stats?: MessagingDeliveryStats) => {
    if (!stats || stats.total === 0) {
      return <span className="fa-muted">—</span>;
    }
    const percent = Math.round((stats.sent / stats.total) * 100);
    return (
      <div className="fa-campaign-progress">
        <Progress
          percent={percent}
          size="small"
          status={stats.failed > 0 ? "exception" : "normal"}
        />
        <span className="fa-muted">
          {t("messaging.progressSummary", {
            sent: stats.sent,
            total: stats.total,
            failed: stats.failed,
          })}
        </span>
      </div>
    );
  };

  const canCancel = (row: CampaignRow) =>
    ["draft", "queued", "sending"].includes(row.status);

  const audienceField = (kind: AudienceKind) =>
    kind === "users" ? "userIds" : kind === "roles" ? "roleIds" : "deptIds";
  const audienceRawField = (kind: AudienceKind) =>
    kind === "users" ? "userIdsRaw" : kind === "roles" ? "roleIdsRaw" : "deptIdsRaw";

  const renderAudienceEditor = () => {
    if (!audienceKind || audienceKind === "all") return null;
    if (denied[audienceKind]) {
      return (
        <Form.Item
          name={audienceRawField(audienceKind)}
          label={t("messaging.audience")}
          rules={[{ required: true }]}
          extra={t("messaging.audienceIdFallback")}
        >
          <Input placeholder={t("messaging.audienceIdPlaceholder")} />
        </Form.Item>
      );
    }
    const field = audienceField(audienceKind);
    const ids = selectedAudienceIds;
    const hint =
      audienceKind === "users"
        ? t("messaging.audienceUsersHint")
        : audienceKind === "roles"
          ? t("messaging.audienceRolesHint")
          : t("messaging.audienceDeptsHint");
    return (
      <Form.Item label={t("messaging.audience")} required>
        <Form.Item name={field} hidden>
          <Input type="hidden" />
        </Form.Item>
        <div className="fa-audience-field">
          <div className="fa-audience-field-values">
            {ids.length ? (
              ids.map((id) => (
                <Tag
                  key={id}
                  closable
                  onClose={(event) => {
                    event.preventDefault();
                    form.setFieldsValue({
                      [field]: ids.filter((item) => item !== id),
                    });
                  }}
                >
                  {audienceLabels.get(id) ?? id}
                </Tag>
              ))
            ) : (
              <span className="fa-muted">{hint}</span>
            )}
          </div>
          <Button size="small" onClick={() => setPickerOpen(true)}>
            {t("messaging.audiencePick")}
          </Button>
        </div>
      </Form.Item>
    );
  };

  const renderStats = (stats?: MessagingDeliveryStats) => {
    if (!stats) return null;
    return (
      <div className="fa-campaign-stats">
        <Statistic title={t("messaging.statTotal")} value={stats.total} />
        <Statistic title={t("messaging.statSent")} value={stats.sent} />
        <Statistic title={t("messaging.statFailed")} value={stats.failed} />
        <Statistic title={t("messaging.statPending")} value={stats.pending} />
        <Statistic title={t("messaging.statSkipped")} value={stats.skipped} />
        <Statistic title={t("messaging.statUncertain")} value={stats.uncertain ?? 0} />
      </div>
    );
  };

  return (
    <AdminPage
      title={t("messaging.campaignsTitle")}
      subtitle={
        resource.initialLoading ? (
          <span className="fa-sk-subtitle" aria-hidden />
        ) : (
          t("messaging.campaignsSub", { total })
        )
      }
      extra={
        <Space wrap>
          {allowCreate ? (
            <Button type="primary" icon={<PlusOutlined />} onClick={() => openComposer()}>
              {t("messaging.compose")}
            </Button>
          ) : null}
          <Button
            icon={<ReloadOutlined />}
            loading={resource.loading}
            onClick={() => void resource.reload()}
          >
            {t("common.refresh")}
          </Button>
        </Space>
      }
    >
      <div className="fa-card fa-table-card">
        <div className="fa-campaign-toolbar">
          <Select
            allowClear
            value={statusFilter || undefined}
            placeholder={t("messaging.statusFilter")}
            style={{ width: 150 }}
            onChange={(value) => {
              setStatusFilter(value ?? "");
              setPage(1);
            }}
            options={STATUS_VALUES.map((status) => ({
              value: status,
              label: t(`messaging.statusValues.${status}`),
            }))}
          />
          <Input.Search
            allowClear
            placeholder={t("messaging.campaignSearch")}
            defaultValue={keyword}
            style={{ width: 240 }}
            onChange={(event) => {
              if (!event.target.value) {
                setKeyword("");
                setPage(1);
              }
            }}
            onSearch={(value) => {
              setKeyword(value.trim());
              setPage(1);
            }}
          />
        </div>
        <Table<CampaignRow>
          className="fa-protable"
          rowKey="id"
          loading={tableLoading(resource.loading, resource.initialLoading && !hasRows)}
          dataSource={rows}
          scroll={{ x: "max-content" }}
          pagination={{
            current: page,
            pageSize,
            total,
            showSizeChanger: true,
            onChange: (nextPage, nextPageSize) => {
              setPage(nextPageSize !== pageSize ? 1 : nextPage);
              setPageSize(nextPageSize);
            },
            showTotal: (count) => t("common.total", { total: count }),
          }}
          locale={{
            emptyText:
              resource.initialLoading && !hasRows ? (
                <ListSurfacePending />
              ) : resource.error ? (
                <AdminState
                  tone="error"
                  title={t("common.loadFailed")}
                  description={resource.error}
                  action={
                    <Button onClick={() => void resource.reload()}>{t("common.retry")}</Button>
                  }
                />
              ) : (
                <AdminState
                  title={t("messaging.campaignsEmptyTitle")}
                  description={t("messaging.campaignsEmptyBody")}
                />
              ),
          }}
          onRow={(row) => ({
            onClick: () => openDetail(row),
            style: { cursor: "pointer" },
          })}
          columns={[
            { title: t("messaging.title"), dataIndex: "title" },
            {
              title: t("messaging.category"),
              dataIndex: "category",
              width: 100,
              render: (value?: string) => (
                <Tag bordered={false}>
                  {t(`messaging.categoryValues.${value || "announce"}`, {
                    defaultValue: value || "announce",
                  })}
                </Tag>
              ),
            },
            {
              title: t("messaging.status"),
              dataIndex: "status",
              width: 100,
              render: (status: string) => (
                <Tag color={STATUS_COLOR[status]}>{t(`messaging.statusValues.${status}`)}</Tag>
              ),
            },
            {
              title: t("messaging.audience"),
              dataIndex: "audience_kind",
              width: 130,
              render: (_: unknown, row) => audienceText(row),
            },
            {
              title: t("messaging.progress"),
              dataIndex: "stats",
              width: 200,
              render: (_: unknown, row) => progress(row.stats),
            },
            {
              title: t("messaging.createdAt"),
              dataIndex: "created_at_unix",
              width: 150,
              render: (ts?: number) =>
                ts ? timeAgo(ts, i18n.language as "zh-CN" | "en-US") : "—",
            },
            {
              title: t("messaging.sentAt"),
              dataIndex: "sent_at_unix",
              width: 150,
              render: (ts?: number | null) =>
                ts ? timeAgo(ts, i18n.language as "zh-CN" | "en-US") : "—",
            },
            {
              title: t("common.operations"),
              key: "actions",
              width: 150,
              render: (_: unknown, row) => (
                <Space size={4} onClick={(event) => event.stopPropagation()}>
                  {allowCreate && row.status === "draft" ? (
                    <Button type="link" size="small" onClick={() => openComposer(row)}>
                      {t("messaging.editDraft")}
                    </Button>
                  ) : null}
                  {allowSend && canCancel(row) ? (
                    <Button type="link" size="small" danger onClick={() => cancelCampaign(row)}>
                      {t("messaging.cancelCampaign")}
                    </Button>
                  ) : null}
                </Space>
              ),
            },
          ]}
        />
      </div>

      <div className="fa-card fa-table-card" style={{ marginTop: 16 }}>
        <Space style={{ marginBottom: 12 }} wrap>
          <strong>{t("messaging.suppressionsTitle")}</strong>
          <Button size="small" onClick={() => setSuppressOpen(true)}>
            {t("messaging.addSuppression")}
          </Button>
        </Space>
        <Table<SuppressionRow>
          className="fa-protable"
          rowKey="id"
          size="small"
          pagination={false}
          dataSource={suppressions}
          locale={{ emptyText: t("messaging.suppressionsEmpty") }}
          columns={[
            {
              title: t("messaging.channel"),
              dataIndex: "channel",
              width: 100,
              render: (ch: string) =>
                t(`messaging.channelValues.${ch}`, { defaultValue: ch }),
            },
            { title: t("messaging.address"), dataIndex: "address" },
            {
              title: t("messaging.reason"),
              dataIndex: "reason",
              render: (v?: string | null) => v || "—",
            },
            {
              title: t("common.operations"),
              key: "ops",
              width: 100,
              render: (_: unknown, row) => (
                <Popconfirm
                  title={`${t("common.delete")}?`}
                  okText={t("common.delete")}
                  okButtonProps={{ danger: true }}
                  onConfirm={() => removeSuppression(row.id)}
                >
                  <Button type="link" danger>
                    {t("common.delete")}
                  </Button>
                </Popconfirm>
              ),
            },
          ]}
        />
      </div>

      <Modal
        title={t("messaging.addSuppression")}
        width={DIALOG_WIDTHS.smallModal}
        open={suppressOpen}
        onCancel={() => setSuppressOpen(false)}
        onOk={() => void addSuppression()}
        okText={t("messaging.addSuppression")}
        cancelText={t("common.cancel")}
        confirmLoading={suppressSaving}
        forceRender
      >
        <Form form={suppressForm} layout="vertical" initialValues={{ channel: "email" }} requiredMark="optional">
          <Form.Item name="channel" label={t("messaging.channel")} rules={[{ required: true }]}>
            <Select
              options={[
                { value: "email", label: t("messaging.channelValues.email") },
                { value: "sms", label: t("messaging.channelValues.sms") },
              ]}
            />
          </Form.Item>
          <Form.Item name="address" label={t("messaging.address")} rules={[{ required: true }]}>
            <Input placeholder="user@example.com / +1555…" />
          </Form.Item>
          <Form.Item name="reason" label={t("messaging.reason")}>
            <Input />
          </Form.Item>
        </Form>
      </Modal>

      <Drawer
        open={Boolean(detail)}
        width={DIALOG_WIDTHS.detailDrawer}
        title={t("messaging.campaignDetailTitle")}
        onClose={() => setDetail(null)}
        footer={
          detail ? (
            <Space wrap>
              {allowCreate && detail.status === "draft" ? (
                <Button onClick={() => openComposer(detail)}>{t("messaging.editDraft")}</Button>
              ) : null}
              <Button
                onClick={() => {
                  setDetail(null);
                  openTab(
                    `/ops/messaging/deliveries?campaign_id=${encodeURIComponent(detail.id)}`,
                  );
                }}
              >
                {t("messaging.viewDeliveries")}
              </Button>
              {allowSend && (detail.stats?.failed ?? 0) > 0 ? (
                <Button onClick={() => void retryFailed(detail)}>
                  {t("messaging.retryFailed")}
                </Button>
              ) : null}
              {allowSend && canCancel(detail) ? (
                <Button danger onClick={() => cancelCampaign(detail)}>
                  {t("messaging.cancelCampaign")}
                </Button>
              ) : null}
            </Space>
          ) : null
        }
      >
        {detail ? (
          <div className="fa-campaign-detail">
            <Descriptions column={1} size="small" bordered>
              <Descriptions.Item label={t("messaging.title")}>{detail.title}</Descriptions.Item>
              <Descriptions.Item label={t("messaging.category")}>
                {t(`messaging.categoryValues.${detail.category || "announce"}`, {
                  defaultValue: detail.category || "announce",
                })}
              </Descriptions.Item>
              <Descriptions.Item label={t("messaging.status")}>
                <Tag color={STATUS_COLOR[detail.status]}>
                  {t(`messaging.statusValues.${detail.status}`)}
                </Tag>
              </Descriptions.Item>
              <Descriptions.Item label={t("messaging.level")}>
                {t(`messaging.levelValues.${detail.level}`, { defaultValue: detail.level })}
              </Descriptions.Item>
              <Descriptions.Item label={t("messaging.audience")}>
                {audienceText(detail)}
              </Descriptions.Item>
              <Descriptions.Item label={t("messaging.channels")}>
                {(detail.channels_json ?? [])
                  .map((ch) => t(`messaging.channelValues.${ch}`, { defaultValue: ch }))
                  .join(" / ") || "—"}
              </Descriptions.Item>
              <Descriptions.Item label={t("messaging.locale")}>
                {t(`messaging.localeValues.${detail.locale || "zh"}`, {
                  defaultValue: detail.locale || "zh",
                })}
              </Descriptions.Item>
              <Descriptions.Item label={t("messaging.createdAt")}>
                {new Date(detail.created_at_unix * 1000).toLocaleString(i18n.language)}
              </Descriptions.Item>
              <Descriptions.Item label={t("messaging.sentAt")}>
                {detail.sent_at_unix
                  ? new Date(detail.sent_at_unix * 1000).toLocaleString(i18n.language)
                  : "—"}
              </Descriptions.Item>
            </Descriptions>
            <section className="fa-campaign-detail-section">
              <strong>{t("messaging.body")}</strong>
              <p className="fa-campaign-detail-body">{detail.body}</p>
            </section>
            <section className="fa-campaign-detail-section">
              <strong>{t("messaging.deliveryOverview")}</strong>
              {renderStats(detail.stats)}
            </section>
          </div>
        ) : null}
      </Drawer>

      <AudiencePickerDialog
        open={pickerOpen && Boolean(audienceKind) && audienceKind !== "all"}
        kind={
          audienceKind === "users" || audienceKind === "roles" || audienceKind === "depts"
            ? audienceKind
            : "users"
        }
        width={DIALOG_WIDTHS.formModal}
        title={t("messaging.audiencePickTitle")}
        value={selectedAudienceIds}
        users={userOptions}
        roles={roleOptions}
        depts={deptTree}
        onSearchUsers={(term) => void searchUsers(term)}
        onCancel={() => setPickerOpen(false)}
        onConfirm={(ids) => {
          if (audienceKind && audienceKind !== "all") {
            form.setFieldsValue({ [audienceField(audienceKind)]: ids });
          }
          setPickerOpen(false);
        }}
      />

      <Modal
        title={draftId ? t("messaging.editDraftTitle") : t("messaging.compose")}
        width={DIALOG_WIDTHS.formModal}
        open={open}
        onCancel={() => setOpen(false)}
        footer={
          <Space wrap>
            <Button onClick={() => setOpen(false)}>{t("common.cancel")}</Button>
            {allowCreate ? (
              <>
                <Button onClick={() => void preview()}>{t("messaging.preview")}</Button>
                <Button loading={submitting} onClick={() => void saveDraft()}>
                  {t("messaging.saveDraft")}
                </Button>
              </>
            ) : null}
            {allowSend ? (
              <Button type="primary" loading={submitting} onClick={() => void send()}>
                {t("messaging.send")}
              </Button>
            ) : null}
          </Space>
        }
        forceRender
      >
        <Form<CampaignForm> form={form} layout="vertical" requiredMark="optional">
          <Form.Item name="category" label={t("messaging.category")}>
            <Select
              options={CATEGORIES.map((category) => ({
                value: category,
                label: t(`messaging.categoryValues.${category}`),
              }))}
              onChange={(category) => {
                const allowed = new Set(
                  channelOptions(
                    channelCaps ?? {
                      in_app: {
                        configured: true,
                        supports_transactional: true,
                        supports_marketing: true,
                      },
                      email: { configured: false },
                      sms: { configured: false },
                    },
                    categoryIntent(category),
                  )
                    .filter((option) => !option.disabled)
                    .map((option) => option.value),
                );
                const next = watchedChannels.filter((channel) =>
                  allowed.has(channel as "in_app" | "email" | "sms"),
                );
                form.setFieldsValue({
                  channels: next.length ? next : ["in_app"],
                });
              }}
            />
          </Form.Item>
          <Form.Item name="locale" label={t("messaging.locale")} rules={[{ required: true }]}>
            <Select
              options={[
                { value: "zh", label: t("messaging.localeValues.zh") },
                { value: "en", label: t("messaging.localeValues.en") },
              ]}
            />
          </Form.Item>
          <Form.Item name="title" label={t("messaging.title")} rules={[{ required: true }]}>
            <Input />
          </Form.Item>
          <Form.Item name="body" label={t("messaging.body")} rules={[{ required: true }]}>
            <Input.TextArea rows={4} />
          </Form.Item>
          <Form.Item name="level" label={t("messaging.level")}>
            <Select
              options={[
                { value: "info", label: t("messaging.levelValues.info") },
                { value: "success", label: t("messaging.levelValues.success") },
                { value: "warning", label: t("messaging.levelValues.warning") },
              ]}
            />
          </Form.Item>
          <Form.Item name="link" label={t("messaging.link")}>
            <Input placeholder="/profile" />
          </Form.Item>
          <Form.Item
            name="audienceKind"
            label={t("messaging.audience")}
            rules={[{ required: true }]}
          >
            <Select options={audienceOptions} />
          </Form.Item>
          {renderAudienceEditor()}
          <Form.Item name="channels" label={t("messaging.channels")}>
            <Select mode="multiple" options={channelSelectOptions} />
          </Form.Item>
          {watchedChannels.includes("sms") ? (
            <>
              <Form.Item
                name="smsTemplateKey"
                label={t("messaging.smsTemplateKey")}
                rules={[{ required: true }]}
              >
                <Select
                  showSearch
                  loading={smsTemplatesQuery.isFetching}
                  options={smsTemplateOptions}
                  placeholder={t("messaging.smsTemplateKey")}
                  notFoundContent={
                    smsTemplatesQuery.isFetching
                      ? undefined
                      : t("messaging.smsTemplateEmpty")
                  }
                />
              </Form.Item>
              <Form.Item
                name="smsParamsJson"
                label={t("messaging.smsParamsJson")}
                rules={[{ required: true }]}
              >
                <Input.TextArea rows={4} />
              </Form.Item>
            </>
          ) : null}
          {channelDisabledHints.length ? (
            <Alert
              type="info"
              showIcon
              message={channelDisabledHints.join(" · ")}
            />
          ) : null}
          {previewText ? <p className="fa-muted">{previewText}</p> : null}
        </Form>
      </Modal>
    </AdminPage>
  );
}
