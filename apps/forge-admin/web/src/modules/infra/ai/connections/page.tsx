import {
  ApiOutlined,
  EditOutlined,
  PlusOutlined,
  ReloadOutlined,
  ThunderboltOutlined,
} from "@ant-design/icons";
import { adminQueryKeys } from "@/core/query/keys";
import { queryPolicy } from "@/core/query/policies";
import { AdminPage } from "@/ui/AdminPage";
import { responsiveTableCell } from "@/ui/responsiveTableCell";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import {
  App,
  Button,
  Space,
  Switch,
  Table,
  Tag,
  Tooltip,
  Typography,
} from "antd";
import { useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import {
  AiCodeValue,
  AiDataSurface,
  AiEmptyState,
  AiEntityIdentity,
  AiOperationTag,
  AiPageToolbar,
  AiStatusTag,
  AiWorkspaceSummary,
} from "../AiUi";
import { aiAdminApi } from "../api";
import { formatRateLimit } from "../presentation";
import { toPresetDraft, type AiPresetDraft } from "../presets";
import { invalidateAiConnectionTree, invalidateAiOverview } from "../query";
import type { AiConnection, AiRateLimitPolicyInput } from "../types";
import { ConnectionDetail } from "./ConnectionDetail";
import { ConnectionEditor } from "./ConnectionEditor";
import {
  admissionPolicyId,
  type ConnectionSave,
  type PolicyFormValues,
  type ProbeState,
} from "./model";

function ProbeTag({ probe }: { probe?: ProbeState }) {
  const { t } = useTranslation();
  if (!probe) {
    return <Typography.Text type="secondary">{t("ai.probeNever")}</Typography.Text>;
  }
  return (
    <Tooltip title={probe.reason}>
      <AiStatusTag
        status={probe.ok ? "ok" : "failed"}
        text={probe.ok ? t("ai.probeEgressOk") : t("ai.probeFailed")}
      />
    </Tooltip>
  );
}

export default function ConnectionsPage() {
  const { t } = useTranslation();
  const { message } = App.useApp();
  const queryClient = useQueryClient();
  const [editorOpen, setEditorOpen] = useState(false);
  const [editing, setEditing] = useState<AiConnection | null>(null);
  const [seedPreset, setSeedPreset] = useState<AiPresetDraft | null>(null);
  const [detailId, setDetailId] = useState<string | null>(null);
  const [probes, setProbes] = useState<Record<string, ProbeState>>({});

  const listQuery = useQuery({
    queryKey: adminQueryKeys.ai.connections(),
    queryFn: async () => {
      const res = await aiAdminApi.listConnections();
      return res.items;
    },
    ...queryPolicy.page,
  });

  const policiesQuery = useQuery({
    queryKey: adminQueryKeys.ai.rateLimitPolicies(),
    queryFn: async () => {
      const res = await aiAdminApi.listRateLimitPolicies();
      return res.items;
    },
    ...queryPolicy.page,
  });

  const presetsQuery = useQuery({
    queryKey: adminQueryKeys.ai.presets(),
    queryFn: async () => {
      const res = await aiAdminApi.listPresets();
      return res.items.map(toPresetDraft);
    },
    ...queryPolicy.reference,
  });

  const overviewQuery = useQuery({
    queryKey: adminQueryKeys.ai.overview(),
    queryFn: () => aiAdminApi.overview(),
    ...queryPolicy.page,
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
  const policiesById = useMemo(
    () =>
      new Map(
        (policiesQuery.data ?? []).map((policy) => [policy.id, policy]),
      ),
    [policiesQuery.data],
  );
  const policyUsage = useMemo(() => {
    const counts = new Map<string, number>();
    for (const route of overviewQuery.data?.effective_routes ?? []) {
      if (!route.admission) continue;
      counts.set(route.admission, (counts.get(route.admission) ?? 0) + 1);
    }
    return counts;
  }, [overviewQuery.data]);

  const saveMutation = useMutation({
    mutationFn: async (body: ConnectionSave) => {
      await aiAdminApi.upsertConnection(body);
      return body.id;
    },
    onSuccess: async (id) => {
      message.success(t("ai.saved"));
      setEditorOpen(false);
      setEditing(null);
      setSeedPreset(null);
      setDetailId(id);
      await Promise.all([
        invalidateAiConnectionTree(queryClient, id),
        invalidateAiOverview(queryClient),
      ]);
    },
    onError: (err: Error) => message.error(err.message),
  });

  const toggleMutation = useMutation({
    mutationFn: ({ row, enabled }: { row: AiConnection; enabled: boolean }) =>
      aiAdminApi.upsertConnection({ ...row, enabled }),
    onSuccess: async () => {
      message.success(t("ai.saved"));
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
    onSuccess: async () => {
      message.success(t("ai.saved"));
      await Promise.all([
        queryClient.invalidateQueries({
          queryKey: adminQueryKeys.ai.rateLimitPolicies(),
        }),
        invalidateAiConnectionTree(queryClient, detailId ?? undefined),
      ]);
    },
    onError: (err: Error) => message.error(err.message),
  });

  const testMutation = useMutation({
    mutationFn: (id: string) => aiAdminApi.testConnection(id),
    onSuccess: (res, id) => {
      if (!res.egress.ok) {
        setProbes((prev) => ({
          ...prev,
          [id]: { ok: false, reason: res.egress.reason ?? undefined },
        }));
        message.error(t("ai.testEgressFail"));
        return;
      }
      setProbes((prev) => ({
        ...prev,
        [id]: {
          ok: true,
          reason: res.authentication.reason ?? undefined,
        },
      }));
      message.success(t("ai.testEgressOkSkippedAuth"));
    },
    onError: (err: Error, id) => {
      setProbes((prev) => ({
        ...prev,
        [id]: { ok: false, reason: err.message || t("ai.testFail") },
      }));
      message.error(err.message || t("ai.testFail"));
    },
  });

  const deleteMutation = useMutation({
    mutationFn: (id: string) => aiAdminApi.deleteConnection(id),
    onSuccess: async (_, id) => {
      message.success(t("ai.saved"));
      setDetailId(null);
      await Promise.all([
        invalidateAiConnectionTree(queryClient, id),
        invalidateAiOverview(queryClient),
      ]);
    },
    onError: (err: Error) => message.error(err.message),
  });

  const detail = detailId ? rows.find((row) => row.id === detailId) ?? null : null;
  const detailPreset = detail?.preset_id
    ? presetsById.get(detail.preset_id) ?? null
    : null;
  const detailPolicy = detail
    ? policiesById.get(admissionPolicyId(detail.id)) ?? null
    : null;
  const detailPolicyUsage =
    detail && detailPolicy ? policyUsage.get(detailPolicy.id) ?? 0 : 0;

  const openCreate = (preset?: AiPresetDraft) => {
    setDetailId(null);
    setEditing(null);
    setSeedPreset(preset ?? null);
    setEditorOpen(true);
  };

  const openEdit = (row: AiConnection) => {
    setDetailId(null);
    setEditing(row);
    setSeedPreset(null);
    setEditorOpen(true);
  };

  const closeEditor = () => {
    setEditorOpen(false);
    setEditing(null);
    setSeedPreset(null);
  };

  const submitPolicy = (values: PolicyFormValues) => {
    if (!detail) return;
    policyMutation.mutate({
      id: admissionPolicyId(detail.id),
      requests_per_minute: values.requests_per_minute ?? null,
      tokens_per_minute: values.tokens_per_minute ?? null,
      max_concurrency: values.max_concurrency ?? null,
      expected_version: detailPolicy?.version,
    });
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
            {t("ai.refresh")}
          </Button>
          <Button
            type="primary"
            icon={<PlusOutlined />}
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
            { label: t("ai.metric.connections"), value: rows.length },
            {
              label: t("ai.metric.activeConnections"),
              value: rows.filter((row) => row.enabled).length,
            },
            {
              label: t("ai.metric.inactiveConnections"),
              value: rows.filter((row) => !row.enabled).length,
            },
            { label: t("ai.metric.presets"), value: presets.length },
          ]}
        />
        <AiDataSurface>
          <Table
            className="fa-responsive-table"
            rowKey="id"
            loading={listQuery.isFetching}
            dataSource={rows}
            pagination={false}
            scroll={{ x: 1520 }}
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
                width: 240,
                onCell: responsiveTableCell(t("ai.connection")),
                render: (value: string, row: AiConnection) => (
                  <AiEntityIdentity
                    title={value || row.id}
                    subtitle={<AiCodeValue>{row.id}</AiCodeValue>}
                  />
                ),
              },
              {
                title: t("ai.preset"),
                dataIndex: "preset_id",
                width: 240,
                onCell: responsiveTableCell(t("ai.preset")),
                render: (value: string | null | undefined) => {
                  const preset = value ? presetsById.get(value) : null;
                  if (!preset) return <Tag>{t("ai.customConnection")}</Tag>;
                  return (
                    <Space orientation="vertical" size={4}>
                      <Typography.Text strong>{preset.display_name}</Typography.Text>
                      <Space wrap size={4}>
                        {preset.suggested_operations.slice(0, 2).map((operation) => (
                          <AiOperationTag key={operation} operation={operation} />
                        ))}
                        {preset.suggested_operations.length > 2 ? (
                          <Tag>+{preset.suggested_operations.length - 2}</Tag>
                        ) : null}
                      </Space>
                    </Space>
                  );
                },
              },
              {
                title: t("ai.baseUrl"),
                dataIndex: "base_url",
                width: 280,
                onCell: responsiveTableCell(t("ai.baseUrl")),
                render: (value: string) => (
                  <Typography.Text
                    code
                    copyable={{ text: value }}
                    ellipsis={{ tooltip: value }}
                  >
                    {value || "—"}
                  </Typography.Text>
                ),
              },
              {
                title: t("ai.connectionRateLimit"),
                key: "rate_limit",
                width: 220,
                onCell: responsiveTableCell(t("ai.connectionRateLimit")),
                render: (_: unknown, row: AiConnection) => {
                  const preset = row.preset_id
                    ? presetsById.get(row.preset_id)
                    : null;
                  const policy = policiesById.get(admissionPolicyId(row.id));
                  const bound = policy ? policyUsage.get(policy.id) ?? 0 : 0;
                  return (
                    <Space orientation="vertical" size={4}>
                      <Typography.Text>
                        {formatRateLimit(
                          policy ?? preset?.rate_limit_defaults,
                        )}
                      </Typography.Text>
                      {policy ? (
                        bound > 0 ? (
                          <Typography.Text type="secondary">
                            {t("ai.policyUsedBy", { count: bound })}
                          </Typography.Text>
                        ) : (
                          <Typography.Text type="warning">
                            {t("ai.policyUnbound")}
                          </Typography.Text>
                        )
                      ) : preset ? (
                        <Typography.Text type="secondary">
                          {t("ai.rateLimitDefaults")}
                        </Typography.Text>
                      ) : null}
                    </Space>
                  );
                },
              },
              {
                title: t("ai.probe"),
                key: "probe",
                width: 150,
                onCell: responsiveTableCell(t("ai.probe")),
                render: (_: unknown, row: AiConnection) => (
                  <ProbeTag probe={probes[row.id]} />
                ),
              },
              {
                title: t("ai.status"),
                dataIndex: "enabled",
                width: 160,
                onCell: responsiveTableCell(t("ai.status")),
                render: (enabled: boolean, row: AiConnection) => (
                  <Space size="small">
                    <Switch
                      size="small"
                      checked={enabled}
                      loading={
                        toggleMutation.isPending &&
                        toggleMutation.variables?.row.id === row.id
                      }
                      onChange={(nextEnabled) =>
                        toggleMutation.mutate({ row, enabled: nextEnabled })
                      }
                    />
                    <Typography.Text type="secondary">
                      {enabled ? t("ai.enabled") : t("ai.disabled")}
                    </Typography.Text>
                  </Space>
                ),
              },
              {
                title: t("ai.actions"),
                key: "actions",
                width: 230,
                onCell: responsiveTableCell(t("ai.actions")),
                render: (_: unknown, row: AiConnection) => (
                  <Space size="small">
                    <Button size="small" onClick={() => setDetailId(row.id)}>
                      {t("ai.open")}
                    </Button>
                    <Button
                      size="small"
                      icon={<EditOutlined />}
                      aria-label={t("ai.editConnection")}
                      onClick={() => openEdit(row)}
                    />
                    <Button
                      size="small"
                      icon={<ThunderboltOutlined />}
                      loading={
                        testMutation.isPending &&
                        testMutation.variables === row.id
                      }
                      onClick={() => testMutation.mutate(row.id)}
                    >
                      {t("ai.test")}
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
        onClose={closeEditor}
        onSubmit={(body) => saveMutation.mutate(body)}
      />

      {detail ? (
        <ConnectionDetail
          connection={detail}
          preset={detailPreset}
          policy={detailPolicy}
          policyUsage={detailPolicyUsage}
          savingPolicy={policyMutation.isPending}
          testing={
            testMutation.isPending && testMutation.variables === detail.id
          }
          deleting={
            deleteMutation.isPending && deleteMutation.variables === detail.id
          }
          onClose={() => setDetailId(null)}
          onEdit={() => openEdit(detail)}
          onTest={() => testMutation.mutate(detail.id)}
          onDelete={() => deleteMutation.mutate(detail.id)}
          onSavePolicy={submitPolicy}
        />
      ) : null}
    </AdminPage>
  );
}
