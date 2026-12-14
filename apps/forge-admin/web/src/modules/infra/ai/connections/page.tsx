import {
  ApiOutlined,
  EditOutlined,
  PlusOutlined,
  ReloadOutlined,
} from "@ant-design/icons";
import { useTenantUiPolicy } from "@/core/auth/tenant-mode";
import { adminQueryKeys } from "@/core/query/keys";
import { queryPolicy } from "@/core/query/policies";
import { AdminPage } from "@/ui/AdminPage";
import { responsiveTableCell } from "@/ui/responsiveTableCell";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { App, Button, Space, Table } from "antd";
import { useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import {
  AiCodeValue,
  AiDataSurface,
  AiEmptyState,
  AiEntityIdentity,
  AiPageToolbar,
  AiStatusTag,
  AiWorkspaceSummary,
} from "../AiUi";
import { aiAdminApi } from "../api";
import { toPresetDraft, type AiPresetDraft } from "../presets";
import { invalidateAiConnectionTree, invalidateAiOverview } from "../query";
import type {
  AiConnection,
  AiProviderPreset,
  AiRateLimitPolicy,
  AiRateLimitPolicyInput,
} from "../types";
import { ConnectionDetail } from "./ConnectionDetail";
import { ConnectionEditor } from "./ConnectionEditor";
import { admissionPolicyId, type ConnectionSave, type PolicyFormValues } from "./model";

export default function ConnectionsPage() {
  const { t } = useTranslation();
  const tenantUi = useTenantUiPolicy();
  const readOnlyShared = tenantUi.mode === "required" && !tenantUi.isPlatformAdmin;
  const { message } = App.useApp();
  const queryClient = useQueryClient();
  const [editorOpen, setEditorOpen] = useState(false);
  const [editing, setEditing] = useState<AiConnection | null>(null);
  const [seedPreset, setSeedPreset] = useState<AiPresetDraft | null>(null);
  const [detail, setDetail] = useState<AiConnection | null>(null);

  const listQuery = useQuery({
    queryKey: adminQueryKeys.ai.connections(),
    queryFn: async () => {
      const res = await aiAdminApi.listConnections();
      return (res.items ?? []) as AiConnection[];
    },
    ...queryPolicy.page,
  });

  const policiesQuery = useQuery({
    queryKey: adminQueryKeys.ai.rateLimitPolicies(),
    queryFn: async () => {
      const res = await aiAdminApi.listRateLimitPolicies();
      return (res.items ?? []) as AiRateLimitPolicy[];
    },
    ...queryPolicy.page,
  });

  const presetsQuery = useQuery({
    queryKey: adminQueryKeys.ai.presets(),
    queryFn: async () => {
      const res = await aiAdminApi.listPresets();
      return (res.items ?? []).map((item) => toPresetDraft(item as AiProviderPreset));
    },
    ...queryPolicy.reference,
  });

  const overviewQuery = useQuery({
    queryKey: adminQueryKeys.ai.overview(),
    queryFn: () => aiAdminApi.overview(),
    ...queryPolicy.reference,
  });

  const saveMutation = useMutation({
    mutationFn: (body: ConnectionSave) =>
      body.version != null
        ? aiAdminApi.upsertConnection(body, body.version)
        : aiAdminApi.upsertConnection(body),
    onSuccess: async () => {
      message.success(t("common.saved"));
      setEditorOpen(false);
      setEditing(null);
      setSeedPreset(null);
      await Promise.all([
        invalidateAiConnectionTree(queryClient),
        invalidateAiOverview(queryClient),
      ]);
    },
    onError: (err: Error) => message.error(err.message),
  });

  const deleteMutation = useMutation({
    mutationFn: (conn: AiConnection) =>
      aiAdminApi.deleteConnection(conn.id, conn.version),
    onSuccess: async () => {
      message.success(t("common.deleted"));
      setDetail(null);
      await Promise.all([
        invalidateAiConnectionTree(queryClient),
        invalidateAiOverview(queryClient),
      ]);
    },
    onError: (err: Error) => message.error(err.message),
  });

  const policyMutation = useMutation({
    mutationFn: (body: AiRateLimitPolicyInput) =>
      aiAdminApi.upsertRateLimitPolicy(body),
    onSuccess: async (_data, variables) => {
      message.success(t("common.saved"));
      const connectionId = detail?.id;
      await Promise.all([
        queryClient.invalidateQueries({
          queryKey: adminQueryKeys.ai.rateLimitPolicies(),
        }),
        invalidateAiConnectionTree(queryClient, connectionId),
        invalidateAiOverview(queryClient),
      ]);
      void variables;
    },
    onError: (err: Error) => message.error(err.message),
  });

  const testMutation = useMutation({
    mutationFn: (id: string) => aiAdminApi.testConnection(id),
    onSuccess: (res) => {
      const egress = res?.egress as { ok?: boolean | null } | undefined;
      const auth = res?.authentication as { skipped?: boolean } | undefined;
      if (egress?.ok === false) {
        message.error(t("ai.testEgressFail"));
        return;
      }
      if (egress?.ok === true && auth?.skipped) {
        message.success(t("ai.testEgressOkSkippedAuth"));
        return;
      }
      message.info(t("ai.testSkipped"));
    },
    onError: (err: Error) => message.error(err.message || t("ai.testFail")),
  });

  const rows = useMemo(() => listQuery.data ?? [], [listQuery.data]);
  const presets = useMemo(() => presetsQuery.data ?? [], [presetsQuery.data]);
  const presetsById = useMemo(
    () => new Map(presets.map((preset) => [preset.id, preset])),
    [presets],
  );
  const existingIds = useMemo(
    () => new Set(rows.map((row) => row.id)),
    [rows],
  );

  const detailPolicy = detail
    ? (policiesQuery.data?.find((policy) => policy.id === admissionPolicyId(detail.id)) ??
      policiesQuery.data?.find((policy) => policy.id === detail.id) ??
      null)
    : null;

  const policyUsage = useMemo(() => {
    if (!detail) return 0;
    const policyId = admissionPolicyId(detail.id);
    const routes = overviewQuery.data?.effective_routes ?? [];
    return routes.filter((row) => row.admission === policyId).length;
  }, [detail, overviewQuery.data?.effective_routes]);

  const openCreate = (preset?: AiPresetDraft) => {
    setEditing(null);
    setSeedPreset(preset ?? null);
    setEditorOpen(true);
  };

  const openEdit = (row: AiConnection) => {
    setDetail(null);
    setSeedPreset(null);
    setEditing(row);
    setEditorOpen(true);
  };

  return (
    <AdminPage
      className="fa-ai-page"
      title={t("ai.connectionsTitle")}
      extra={
        <AiPageToolbar>
          <Button
            icon={<ReloadOutlined />}
            onClick={() => void listQuery.refetch()}
            loading={listQuery.isFetching}
          >
            {t("common.refresh")}
          </Button>
          <Button
            type="primary"
            icon={<PlusOutlined />}
            disabled={readOnlyShared}
            onClick={() => openCreate()}
          >
            {t("ai.addConnection")}
          </Button>
        </AiPageToolbar>
      }
    >
      <div className="fa-ai-workspace">
        <AiWorkspaceSummary
          icon={<ApiOutlined />}
          title={t("ai.connectionsTitle")}
          description={t("ai.connectionsHint")}
          metrics={[
            {
              label: t("ai.metric.connections"),
              value: rows.length,
            },
            {
              label: t("ai.metric.activeConnections"),
              value: rows.filter((row) => row.enabled).length,
            },
            {
              label: t("ai.metric.providers"),
              value: presets.length,
            },
          ]}
        />
        <AiDataSurface>
          <Table
            className="fa-responsive-table"
            rowKey="id"
            loading={listQuery.isFetching}
            dataSource={rows}
            locale={{
              emptyText: (
                <AiEmptyState
                  title={t("ai.emptyConnectionsTitle")}
                  description={t("ai.emptyConnectionsBody")}
                  action={
                    <Button type="primary" onClick={() => openCreate()}>
                      {t("ai.addConnection")}
                    </Button>
                  }
                />
              ),
            }}
            columns={[
              {
                title: t("ai.connection"),
                dataIndex: "display_name",
                onCell: responsiveTableCell(t("ai.connection")),
                render: (value: string, row: AiConnection) => (
                  <AiEntityIdentity
                    title={value || row.id}
                    subtitle={<AiCodeValue>{row.id}</AiCodeValue>}
                    meta={
                      <AiStatusTag
                        status={row.enabled ? "enabled" : "disabled"}
                        text={row.enabled ? t("ai.enabled") : t("ai.disabled")}
                      />
                    }
                  />
                ),
              },
              {
                title: t("ai.provider"),
                dataIndex: "preset_id",
                onCell: responsiveTableCell(t("ai.provider")),
                render: (value?: string | null) =>
                  value
                    ? (presetsById.get(value)?.display_name ?? value)
                    : t("ai.customConnection"),
              },
              {
                title: t("ai.baseUrl"),
                dataIndex: "base_url",
                ellipsis: true,
                onCell: responsiveTableCell(t("ai.baseUrl")),
                render: (value: string) => (
                  <AiCodeValue title={value}>{value || "—"}</AiCodeValue>
                ),
              },
              {
                title: t("common.operations"),
                key: "actions",
                onCell: responsiveTableCell(t("common.operations")),
                render: (_: unknown, row: AiConnection) => (
                  <Space>
                    <Button
                      type="link"
                      size="small"
                      onClick={() => setDetail(row)}
                    >
                      {t("ai.manageCredentials")}
                    </Button>
                    <Button
                      type="link"
                      size="small"
                      icon={<EditOutlined aria-hidden />}
                      disabled={readOnlyShared}
                      onClick={() => openEdit(row)}
                    >
                      {t("common.edit")}
                    </Button>
                  </Space>
                ),
              },
            ]}
          />
        </AiDataSurface>
      </div>

      <ConnectionEditor
        open={editorOpen}
        editing={editing}
        seedPreset={seedPreset}
        presets={presets}
        existingIds={existingIds}
        saving={saveMutation.isPending}
        onClose={() => {
          setEditorOpen(false);
          setEditing(null);
          setSeedPreset(null);
        }}
        onSubmit={(body) => saveMutation.mutate(body)}
      />

      {detail ? (
        <ConnectionDetail
          connection={detail}
          preset={
            detail.preset_id ? (presetsById.get(detail.preset_id) ?? null) : null
          }
          policy={detailPolicy}
          policyUsage={policyUsage}
          savingPolicy={policyMutation.isPending}
          testing={testMutation.isPending && testMutation.variables === detail.id}
          deleting={deleteMutation.isPending}
          readOnly={readOnlyShared}
          onClose={() => setDetail(null)}
          onEdit={() => openEdit(detail)}
          onTest={() => testMutation.mutate(detail.id)}
          onDelete={() => deleteMutation.mutate(detail)}
          onSavePolicy={(values: PolicyFormValues) =>
            policyMutation.mutate({
              id: admissionPolicyId(detail.id),
              requests_per_minute: values.requests_per_minute ?? null,
              tokens_per_minute: values.tokens_per_minute ?? null,
              max_concurrency: values.max_concurrency ?? null,
              expected_version: detailPolicy?.version,
            })
          }
        />
      ) : null}
    </AdminPage>
  );
}
