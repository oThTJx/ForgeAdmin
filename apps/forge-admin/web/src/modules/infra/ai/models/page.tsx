import {
  DeleteOutlined,
  DeploymentUnitOutlined,
  EditOutlined,
  PlusOutlined,
  ReloadOutlined,
} from "@ant-design/icons";
import { useTenantUiPolicy } from "@/core/auth/tenant-mode";
import { DIALOG_WIDTHS } from "@/core/platform/dialogs";
import { adminQueryKeys } from "@/core/query/keys";
import { queryPolicy } from "@/core/query/policies";
import { AdminPage } from "@/ui/AdminPage";
import { responsiveTableCell } from "@/ui/responsiveTableCell";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import {
  App,
  AutoComplete,
  Button,
  Col,
  Collapse,
  Drawer,
  Form,
  Input,
  InputNumber,
  Popconfirm,
  Radio,
  Row,
  Select,
  Space,
  Switch,
  Table,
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
  AiSection,
  AiStatusTag,
  AiWorkspaceSummary,
} from "../AiUi";
import { AiParamEditor } from "../AiParamEditor";
import { aiAdminApi } from "../api";
import { deploymentAdmissionPolicyId } from "../connections/model";
import {
  decodeParamForm,
  encodeParamForm,
  supportsChatParams,
  type AiParamFormValues,
} from "../params";
import {
  adaptersForOperation,
  billingKindsForOperation,
  billingPayload,
  capabilityFieldsForOperation,
  decodeBilling,
  defaultBillingKind,
  defaultCapabilities,
  deploymentStatus,
  endpointPathForAdapter,
  mergeCatalogWithLive,
  modelsForOperation,
  nextDeploymentId,
  PRESET_ONLY_OPERATIONS,
  resolveEndpointForOperation,
  SUPPORTED_OPERATIONS,
  toPresetDraft,
  type BillingKind,
  type SupportedOperation,
} from "../presets";
import { invalidateAiModels, invalidateAiOverview } from "../query";
import type {
  AiConnection,
  AiModelDeployment,
  AiProviderPreset,
  AiRateLimitPolicy,
  AiSuggestedModel,
} from "../types";

type ModelForm = {
  alias: string;
  connection_id: string;
  upstream_model: string;
  operation: SupportedOperation;
  enabled: boolean;
  adapter_id: string;
  endpoint_path: string;
  billing_kind: BillingKind;
  input_per_million?: number;
  output_per_million?: number;
  price_per_image?: number;
  price_per_second?: number;
  price_per_character?: number;
  conformance: string;
  requests_per_minute?: number | null;
  tokens_per_minute?: number | null;
  max_concurrency?: number | null;
  cap_tools?: boolean;
  cap_json_schema?: boolean;
  cap_streaming?: boolean;
  cap_vision?: boolean;
  cap_context_window?: number;
  cap_max_output_tokens?: number;
  cap_embedding_dimensions?: number | null;
  cap_rerank_max_docs?: number | null;
} & AiParamFormValues;

function capabilitiesFromForm(values: ModelForm) {
  return {
    tools: Boolean(values.cap_tools),
    json_schema: Boolean(values.cap_json_schema),
    streaming: Boolean(values.cap_streaming),
    vision: Boolean(values.cap_vision),
    context_window: Number(values.cap_context_window ?? 0),
    max_output_tokens: Number(values.cap_max_output_tokens ?? 0),
    embedding_dimensions: values.cap_embedding_dimensions ?? null,
    rerank_max_docs: values.cap_rerank_max_docs ?? null,
  };
}

function capabilityFormValues(
  operation: SupportedOperation,
  handler?: {
    tools?: boolean;
    json_schema?: boolean;
    streaming?: boolean;
    vision?: boolean;
    context_window?: number;
    max_output_tokens?: number;
    embedding_dimensions?: number | null;
    rerank_max_docs?: number | null;
  },
) {
  const defaults = defaultCapabilities(operation);
  return {
    cap_tools: handler?.tools ?? defaults.tools,
    cap_json_schema: handler?.json_schema ?? defaults.json_schema,
    cap_streaming: handler?.streaming ?? defaults.streaming,
    cap_vision: handler?.vision ?? defaults.vision,
    cap_context_window: handler?.context_window ?? defaults.context_window,
    cap_max_output_tokens:
      handler?.max_output_tokens ?? defaults.max_output_tokens,
    cap_embedding_dimensions:
      handler?.embedding_dimensions ?? defaults.embedding_dimensions ?? undefined,
    cap_rerank_max_docs:
      handler?.rerank_max_docs ?? defaults.rerank_max_docs ?? undefined,
  };
}

function toDeployment(
  values: ModelForm,
  id: string,
): Record<string, unknown> {
  const chatParams = supportsChatParams(values.operation);
  return {
    id,
    alias: values.alias,
    connection_id: values.connection_id,
    upstream_model: values.upstream_model,
    operation: values.operation,
    enabled: values.enabled,
    endpoint: {
      adapter_id: values.adapter_id,
      endpoint_path: values.endpoint_path,
      method: "post",
    },
    capabilities: capabilitiesFromForm(values),
    billing: billingPayload(values.billing_kind, values),
    default_params: chatParams ? encodeParamForm(values) ?? {} : {},
    conformance: values.conformance,
  };
}

export default function ModelsPage() {
  const { t } = useTranslation();
  const { message } = App.useApp();
  const queryClient = useQueryClient();
  const tenantUi = useTenantUiPolicy();
  const readOnlyShared = tenantUi.mode === "multi" && !tenantUi.isPlatformAdmin;
  const [form] = Form.useForm<ModelForm>();
  const [open, setOpen] = useState(false);
  const [editingId, setEditingId] = useState<string | null>(null);
  const [liveModelIds, setLiveModelIds] = useState<string[]>([]);
  const billingKind = Form.useWatch("billing_kind", form);
  const operation = Form.useWatch("operation", form);
  const watchedAdapterId = Form.useWatch("adapter_id", form);
  const watchedConnectionId = Form.useWatch("connection_id", form);

  const modelsQuery = useQuery({
    queryKey: adminQueryKeys.ai.models(),
    queryFn: async () => {
      const res = await aiAdminApi.listModels();
      return (res.items ?? []) as AiModelDeployment[];
    },
    ...queryPolicy.page,
  });

  const connectionsQuery = useQuery({
    queryKey: adminQueryKeys.ai.connections(),
    queryFn: async () => {
      const res = await aiAdminApi.listConnections();
      return (res.items ?? []) as AiConnection[];
    },
    ...queryPolicy.reference,
  });

  const policiesQuery = useQuery({
    queryKey: adminQueryKeys.ai.rateLimitPolicies(),
    queryFn: async () => {
      const res = await aiAdminApi.listRateLimitPolicies();
      return (res.items ?? []) as AiRateLimitPolicy[];
    },
    ...queryPolicy.reference,
  });

  const presetsQuery = useQuery({
    queryKey: adminQueryKeys.ai.presets(),
    queryFn: async () => {
      const res = await aiAdminApi.listPresets();
      return (res.items ?? []).map((item) => toPresetDraft(item as AiProviderPreset));
    },
    ...queryPolicy.reference,
  });

  const presetsById = useMemo(
    () => new Map((presetsQuery.data ?? []).map((preset) => [preset.id, preset])),
    [presetsQuery.data],
  );

  const presetForConnection = (connectionId?: string) => {
    const connection = connectionsQuery.data?.find((item) => item.id === connectionId);
    if (!connection?.preset_id) return null;
    return presetsById.get(connection.preset_id) ?? null;
  };

  const catalogModels = useMemo(
    () =>
      mergeCatalogWithLive(
        modelsForOperation(
          presetForConnection(watchedConnectionId),
          operation ?? "chat",
        ),
        liveModelIds,
        operation ?? "chat",
      ),
    // presetForConnection is stable for a given connection id + presets map
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [watchedConnectionId, operation, liveModelIds, presetsById, connectionsQuery.data],
  );

  const existingIds = useMemo(
    () => new Set((modelsQuery.data ?? []).map((row) => row.id)),
    [modelsQuery.data],
  );

  const saveMutation = useMutation({
    mutationFn: async ({
      deployment,
      rateLimit,
    }: {
      deployment: Record<string, unknown>;
      rateLimit: {
        requests_per_minute?: number | null;
        tokens_per_minute?: number | null;
        max_concurrency?: number | null;
      };
    }) => {
      const expectedVersion = editingId
        ? rows.find((row) => row.id === editingId)?.version
        : undefined;
      const saved = await (expectedVersion != null
        ? aiAdminApi.upsertModel(
            deployment as AiModelDeployment,
            expectedVersion,
          )
        : aiAdminApi.upsertModel(deployment as AiModelDeployment));
      const deploymentId = String(deployment.id);
      const policyId = deploymentAdmissionPolicyId(deploymentId);
      const existing = policiesQuery.data?.find((policy) => policy.id === policyId);
      const hasLimits =
        rateLimit.requests_per_minute != null ||
        rateLimit.tokens_per_minute != null ||
        rateLimit.max_concurrency != null;
      if (hasLimits || existing) {
        await aiAdminApi.upsertRateLimitPolicy({
          id: policyId,
          requests_per_minute: rateLimit.requests_per_minute ?? null,
          tokens_per_minute: rateLimit.tokens_per_minute ?? null,
          max_concurrency: rateLimit.max_concurrency ?? null,
          expected_version: existing?.version,
        });
      }
      return saved;
    },
    onSuccess: async () => {
      message.success(t("common.saved"));
      setOpen(false);
      setEditingId(null);
      form.resetFields();
      await Promise.all([
        invalidateAiModels(queryClient),
        invalidateAiOverview(queryClient),
        queryClient.invalidateQueries({
          queryKey: adminQueryKeys.ai.rateLimitPolicies(),
        }),
      ]);
    },
    onError: (err: Error) => message.error(err.message),
  });

  const deleteMutation = useMutation({
    mutationFn: (row: AiModelDeployment) =>
      aiAdminApi.deleteModel(row.id, row.version),
    onSuccess: async () => {
      message.success(t("common.deleted"));
      await Promise.all([
        invalidateAiModels(queryClient),
        invalidateAiOverview(queryClient),
        queryClient.invalidateQueries({
          queryKey: adminQueryKeys.ai.rateLimitPolicies(),
        }),
      ]);
    },
    onError: (err: Error) => message.error(err.message),
  });

  const applyCatalogModel = (model: AiSuggestedModel) => {
    form.setFieldsValue({
      upstream_model: model.upstream_model,
      alias: model.label || model.upstream_model,
      input_per_million: model.input_per_million ?? form.getFieldValue("input_per_million"),
      output_per_million:
        model.output_per_million ?? form.getFieldValue("output_per_million"),
    });
  };

  const liveDiscoverMutation = useMutation({
    mutationFn: (connectionId: string) =>
      aiAdminApi.discoverConnectionModels(connectionId),
    onSuccess: (res) => {
      const items = Array.isArray(res?.items) ? res.items : [];
      const ids = items
        .map((item) => item?.id)
        .filter((id): id is string => Boolean(id));
      setLiveModelIds(ids);
      if (res?.connection_id) {
        void queryClient.setQueryData(
          adminQueryKeys.ai.discoveredModels(res.connection_id),
          ids,
        );
      }
      message.success(t("ai.liveModelsLoaded", { count: ids.length }));
    },
    onError: (err: Error) => message.error(err.message || t("ai.liveModelsFail")),
  });

  const syncEndpoint = (
    connectionId: string | undefined,
    nextOperation: SupportedOperation,
    resetOperationFields = true,
  ) => {
    const preset = presetForConnection(connectionId);
    const endpoint = resolveEndpointForOperation(nextOperation, preset);
    form.setFieldsValue({
      operation: nextOperation,
      adapter_id: endpoint.adapter_id,
      endpoint_path: endpoint.endpoint_path,
      ...(resetOperationFields
        ? {
            billing_kind: defaultBillingKind(nextOperation),
            conformance: PRESET_ONLY_OPERATIONS.has(nextOperation)
              ? "contract_first"
              : "unknown",
            ...capabilityFormValues(
              nextOperation,
              preset?.capability_defaults?.[nextOperation],
            ),
            ...(supportsChatParams(nextOperation)
              ? {}
              : {
                  temperature: undefined,
                  top_p: undefined,
                  seed: undefined,
                  stop: undefined,
                  max_output_tokens: undefined,
                  thinking_mode: undefined,
                  thinking_effort: undefined,
                  extra_json: undefined,
                }),
          }
        : {}),
    });
  };

  const fillCreateForm = () => {
    const connectionId = connectionsQuery.data?.[0]?.id;
    const nextOperation: SupportedOperation = "chat";
    form.setFieldsValue({
      alias: "",
      connection_id: connectionId,
      upstream_model: "",
      operation: nextOperation,
      enabled: true,
      adapter_id: "",
      endpoint_path: "",
      billing_kind: defaultBillingKind(nextOperation),
      input_per_million: 0.15,
      output_per_million: 0.6,
      conformance: "unknown",
      requests_per_minute: undefined,
      tokens_per_minute: undefined,
      max_concurrency: undefined,
      ...decodeParamForm(null),
      ...capabilityFormValues(nextOperation),
    });
    syncEndpoint(connectionId, nextOperation);
  };

  const fillEditForm = (row: AiModelDeployment) => {
    setLiveModelIds(
      (queryClient.getQueryData(adminQueryKeys.ai.discoveredModels(row.connection_id)) as
        | string[]
        | undefined) ?? [],
    );
    const policy = policiesQuery.data?.find(
      (item) => item.id === deploymentAdmissionPolicyId(row.id),
    );
    const op = row.operation as SupportedOperation;
    form.setFieldsValue({
      alias: row.alias,
      connection_id: row.connection_id,
      upstream_model: row.upstream_model,
      operation: op,
      enabled: row.enabled,
      adapter_id: row.endpoint?.adapter_id ?? "",
      endpoint_path: row.endpoint?.endpoint_path ?? "",
      ...decodeBilling(row.billing),
      conformance: row.conformance ?? "unknown",
      requests_per_minute: policy?.requests_per_minute ?? undefined,
      tokens_per_minute: policy?.tokens_per_minute ?? undefined,
      max_concurrency: policy?.max_concurrency ?? undefined,
      ...capabilityFormValues(op, row.capabilities),
      ...decodeParamForm(row.default_params),
    });
  };

  const openCreate = () => {
    setEditingId(null);
    setLiveModelIds([]);
    form.resetFields();
    setOpen(true);
  };

  const openEdit = (row: AiModelDeployment) => {
    setEditingId(row.id);
    form.resetFields();
    setOpen(true);
  };

  const rows = modelsQuery.data ?? [];
  const capabilityFields = capabilityFieldsForOperation(operation ?? "chat");
  const readyCount = rows.filter(
    (row) => deploymentStatus(row.operation, row.conformance ?? "unknown") === "ready",
  ).length;
  const operationCount = new Set(rows.map((row) => row.operation)).size;
  const connectionName = (id: string) =>
    connectionsQuery.data?.find((connection) => connection.id === id)?.display_name ??
    id;

  return (
    <AdminPage
      className="fa-ai-page"
      title={t("ai.modelsTitle")}
      extra={
        <AiPageToolbar>
          <Button
            icon={<ReloadOutlined />}
            onClick={() => void modelsQuery.refetch()}
            loading={modelsQuery.isFetching}
          >
            {t("common.refresh")}
          </Button>
          <Button
            type="primary"
            icon={<PlusOutlined />}
            disabled={readOnlyShared}
            onClick={() => openCreate()}
          >
            {t("ai.addModel")}
          </Button>
        </AiPageToolbar>
      }
    >
      <div className="fa-ai-workspace">
        <AiWorkspaceSummary
          icon={<DeploymentUnitOutlined />}
          title={t("ai.modelsTitle")}
          description={t("ai.modelsHint")}
          metrics={[
            {
              label: t("ai.metric.deployments"),
              value: rows.length,
            },
            {
              label: t("ai.metric.readyDeployments"),
              value: readyCount,
            },
            {
              label: t("ai.metric.operations"),
              value: operationCount,
            },
          ]}
        />
        <AiDataSurface>
          <Table
            className="fa-responsive-table"
            rowKey="id"
            loading={modelsQuery.isFetching}
            dataSource={rows}
            locale={{
              emptyText: (
                <AiEmptyState
                  title={t("ai.emptyModelsTitle")}
                  description={t("ai.emptyModelsBody")}
                  action={
                    <Button type="primary" onClick={() => openCreate()}>
                      {t("ai.addModel")}
                    </Button>
                  }
                />
              ),
            }}
            columns={[
              {
                title: t("ai.alias"),
                dataIndex: "alias",
                onCell: responsiveTableCell(t("ai.alias")),
                render: (value: string, row: AiModelDeployment) => (
                  <AiEntityIdentity
                    title={value || row.id}
                    subtitle={<AiCodeValue>{row.id}</AiCodeValue>}
                    meta={
                      <AiStatusTag status={row.enabled ? "enabled" : "disabled"} />
                    }
                  />
                ),
              },
              {
                title: t("ai.upstreamModel"),
                dataIndex: "upstream_model",
                onCell: responsiveTableCell(t("ai.upstreamModel")),
                render: (value: string) => <AiCodeValue>{value}</AiCodeValue>,
              },
              {
                title: t("ai.operation"),
                dataIndex: "operation",
                onCell: responsiveTableCell(t("ai.operation")),
                render: (value: string) => <AiOperationTag operation={value} />,
              },
              {
                title: t("ai.connection"),
                dataIndex: "connection_id",
                onCell: responsiveTableCell(t("ai.connection")),
                render: (value: string) => connectionName(value),
              },
              {
                title: t("ai.status"),
                key: "status",
                onCell: responsiveTableCell(t("ai.status")),
                render: (_: unknown, row: AiModelDeployment) => (
                  <AiStatusTag
                    status={deploymentStatus(
                      row.operation,
                      row.conformance ?? "unknown",
                    )}
                    testId={`status-${row.id}`}
                  />
                ),
              },
              {
                title: t("common.operations"),
                key: "actions",
                onCell: responsiveTableCell(t("common.operations")),
                render: (_: unknown, row: AiModelDeployment) => (
                  <Space size={4}>
                    <Button
                      type="link"
                      size="small"
                      icon={<EditOutlined aria-hidden />}
                      onClick={() => openEdit(row)}
                    >
                      {t("common.edit")}
                    </Button>
                    <Popconfirm
                      title={t("ai.deleteModelConfirm")}
                      okText={t("common.delete")}
                      cancelText={t("common.cancel")}
                      onConfirm={() => deleteMutation.mutate(row)}
                    >
                      <Button
                        type="link"
                        size="small"
                        danger
                        icon={<DeleteOutlined aria-hidden />}
                        disabled={readOnlyShared}
                        loading={
                          deleteMutation.isPending &&
                          deleteMutation.variables?.id === row.id
                        }
                      >
                        {t("common.delete")}
                      </Button>
                    </Popconfirm>
                  </Space>
                ),
              },
            ]}
          />
        </AiDataSurface>
      </div>

      <Drawer
        title={editingId ? t("ai.editModel") : t("ai.addModel")}
        open={open}
        onClose={() => {
          setOpen(false);
          setEditingId(null);
          form.resetFields();
        }}
        afterOpenChange={(visible) => {
          if (!visible) return;
          if (editingId) {
            const row = rows.find((item) => item.id === editingId);
            if (row) fillEditForm(row);
            return;
          }
          fillCreateForm();
        }}
        size={DIALOG_WIDTHS.formDrawerWide}
        forceRender
        extra={
          <Space>
            <Button
              htmlType="button"
              onClick={() => {
                setOpen(false);
                setEditingId(null);
                form.resetFields();
              }}
            >
              {t("common.cancel")}
            </Button>
            <Button
              type="primary"
              htmlType="button"
              loading={saveMutation.isPending}
              disabled={readOnlyShared}
              onClick={() => form.submit()}
            >
              {t("common.save")}
            </Button>
          </Space>
        }
      >
        <Form
          form={form}
          layout="vertical"
          disabled={readOnlyShared}
          onFinish={(values) => {
            const id =
              editingId ??
              nextDeploymentId(
                values.connection_id,
                values.operation,
                values.upstream_model,
                existingIds,
              );
            saveMutation.mutate({
              deployment: toDeployment(values, id),
              rateLimit: {
                requests_per_minute: values.requests_per_minute ?? null,
                tokens_per_minute: values.tokens_per_minute ?? null,
                max_concurrency: values.max_concurrency ?? null,
              },
            });
          }}
          requiredMark="optional"
        >
          <AiSection
            title={t("ai.sectionIdentity")}
            description={t("ai.sectionIdentityHint")}
          >
            <Form.Item
              name="connection_id"
              label={t("ai.connection")}
              rules={[{ required: true }]}
            >
              <Select
                showSearch
                optionFilterProp="label"
                options={(connectionsQuery.data ?? []).map((connection) => ({
                  value: connection.id,
                  label: connection.display_name || connection.id,
                }))}
                onChange={(nextConnectionId: string) => {
                  setLiveModelIds(
                    (queryClient.getQueryData(
                      adminQueryKeys.ai.discoveredModels(nextConnectionId),
                    ) as string[] | undefined) ?? [],
                  );
                  const preset = presetForConnection(nextConnectionId);
                  const allowed = Object.keys(preset?.operation_defaults ?? {});
                  const currentOp = form.getFieldValue("operation") as
                    | SupportedOperation
                    | undefined;
                  const nextOperation = (
                    currentOp &&
                    (allowed.length === 0 || allowed.includes(currentOp))
                      ? currentOp
                      : ((SUPPORTED_OPERATIONS.find((op) => allowed.includes(op)) ??
                          currentOp ??
                          "chat") as SupportedOperation)
                  );
                  const operationChanged = nextOperation !== currentOp;
                  syncEndpoint(nextConnectionId, nextOperation, operationChanged);
                  if (operationChanged) {
                    form.setFieldValue("upstream_model", "");
                  }
                }}
              />
            </Form.Item>
            <Form.Item
              name="operation"
              label={t("ai.operation")}
              rules={[{ required: true }]}
              extra={
                editingId ? t("ai.operationLockedHint") : t("ai.oneOperationHint")
              }
            >
              <Select
                disabled={Boolean(editingId)}
                options={(() => {
                  const preset = presetForConnection(watchedConnectionId);
                  const allowed = Object.keys(preset?.operation_defaults ?? {});
                  const ops =
                    allowed.length > 0
                      ? SUPPORTED_OPERATIONS.filter((op) => allowed.includes(op))
                      : [...SUPPORTED_OPERATIONS];
                  const current = operation as SupportedOperation | undefined;
                  if (current && !ops.includes(current)) ops.push(current);
                  return ops.map((op) => ({
                    value: op,
                    label: t(`ai.operationLabel.${op}`),
                  }));
                })()}
                onChange={(nextOperation: SupportedOperation) => {
                  syncEndpoint(watchedConnectionId, nextOperation);
                  form.setFieldValue("upstream_model", "");
                }}
              />
            </Form.Item>
            <Form.Item
              name="upstream_model"
              label={t("ai.upstreamModel")}
              extra={t("ai.modelsCatalogHint")}
              rules={[{ required: true }]}
            >
              <AutoComplete
                options={catalogModels.map((model) => ({
                  value: model.upstream_model,
                  label: model.label
                    ? `${model.label} (${model.upstream_model})`
                    : model.upstream_model,
                }))}
                filterOption={(input, option) => {
                  const value = String(option?.value ?? "").toLowerCase();
                  const label = String(option?.label ?? "").toLowerCase();
                  const q = input.toLowerCase();
                  return value.includes(q) || label.includes(q);
                }}
                onSelect={(value: string) => {
                  const hit = catalogModels.find(
                    (model) => model.upstream_model === value,
                  );
                  if (hit) applyCatalogModel(hit);
                }}
              >
                <Input
                  allowClear
                  data-testid="model-upstream"
                  placeholder={t("ai.selectUpstreamModel")}
                />
              </AutoComplete>
            </Form.Item>
            <div className="fa-ai-filter-actions" style={{ marginTop: -8, marginBottom: 16 }}>
              <Button
                htmlType="button"
                data-testid="load-live-models"
                loading={liveDiscoverMutation.isPending}
                disabled={!watchedConnectionId || readOnlyShared}
                title={t("ai.loadLiveModelsHint")}
                onClick={(event) => {
                  event.preventDefault();
                  event.stopPropagation();
                  if (watchedConnectionId) {
                    liveDiscoverMutation.mutate(watchedConnectionId);
                  }
                }}
              >
                {t("ai.loadLiveModels")}
              </Button>
            </div>
            <Form.Item
              name="alias"
              label={t("ai.alias")}
              rules={[{ required: true }]}
            >
              <Input data-testid="model-alias" />
            </Form.Item>
            <Form.Item name="enabled" label={t("ai.enabled")} valuePropName="checked">
              <Switch />
            </Form.Item>
          </AiSection>

          <AiSection
            title={t("ai.modelRateLimit")}
            description={t("ai.modelRateLimitHint")}
          >
            <Row gutter={16}>
              <Col xs={24} sm={8}>
                <Form.Item name="requests_per_minute" label={t("ai.rpm")}>
                  <InputNumber
                    style={{ width: "100%" }}
                    min={1}
                    data-testid="model-rpm"
                  />
                </Form.Item>
              </Col>
              <Col xs={24} sm={8}>
                <Form.Item name="tokens_per_minute" label={t("ai.tpm")}>
                  <InputNumber
                    style={{ width: "100%" }}
                    min={1}
                    data-testid="model-tpm"
                  />
                </Form.Item>
              </Col>
              <Col xs={24} sm={8}>
                <Form.Item name="max_concurrency" label={t("ai.concurrency")}>
                  <InputNumber
                    style={{ width: "100%" }}
                    min={1}
                    data-testid="model-concurrency"
                  />
                </Form.Item>
              </Col>
            </Row>
          </AiSection>

          {capabilityFields.length > 0 ? (
            <AiSection
              title={t("ai.sectionCapabilities")}
              description={t("ai.sectionCapabilitiesHint")}
            >
              <Row gutter={16}>
                {capabilityFields.includes(
                  "tools",
                ) ? (
                  <Col xs={12} sm={8}>
                    <Form.Item
                      name="cap_tools"
                      label={t("ai.capTools")}
                      valuePropName="checked"
                    >
                      <Switch />
                    </Form.Item>
                  </Col>
                ) : null}
                {capabilityFields.includes(
                  "json_schema",
                ) ? (
                  <Col xs={12} sm={8}>
                    <Form.Item
                      name="cap_json_schema"
                      label={t("ai.capJsonSchema")}
                      valuePropName="checked"
                    >
                      <Switch />
                    </Form.Item>
                  </Col>
                ) : null}
                {capabilityFields.includes(
                  "streaming",
                ) ? (
                  <Col xs={12} sm={8}>
                    <Form.Item
                      name="cap_streaming"
                      label={t("ai.capStreaming")}
                      valuePropName="checked"
                    >
                      <Switch />
                    </Form.Item>
                  </Col>
                ) : null}
                {capabilityFields.includes(
                  "vision",
                ) ? (
                  <Col xs={12} sm={8}>
                    <Form.Item
                      name="cap_vision"
                      label={t("ai.capVision")}
                      valuePropName="checked"
                    >
                      <Switch />
                    </Form.Item>
                  </Col>
                ) : null}
                {capabilityFields.includes(
                  "context_window",
                ) ? (
                  <Col xs={24} sm={8}>
                    <Form.Item
                      name="cap_context_window"
                      label={t("ai.capContextWindow")}
                    >
                      <InputNumber
                        data-testid="model-context-window"
                        style={{ width: "100%" }}
                        min={0}
                        step={1000}
                      />
                    </Form.Item>
                  </Col>
                ) : null}
                {capabilityFields.includes(
                  "max_output_tokens",
                ) ? (
                  <Col xs={24} sm={8}>
                    <Form.Item
                      name="cap_max_output_tokens"
                      label={t("ai.capMaxOutputTokens")}
                    >
                      <InputNumber
                        data-testid="model-cap-max-output"
                        style={{ width: "100%" }}
                        min={0}
                        step={1}
                      />
                    </Form.Item>
                  </Col>
                ) : null}
                {capabilityFields.includes(
                  "embedding_dimensions",
                ) ? (
                  <Col xs={24} sm={8}>
                    <Form.Item
                      name="cap_embedding_dimensions"
                      label={t("ai.capEmbeddingDimensions")}
                    >
                      <InputNumber
                        data-testid="model-embedding-dimensions"
                        style={{ width: "100%" }}
                        min={1}
                        step={1}
                      />
                    </Form.Item>
                  </Col>
                ) : null}
                {capabilityFields.includes(
                  "rerank_max_docs",
                ) ? (
                  <Col xs={24} sm={8}>
                    <Form.Item
                      name="cap_rerank_max_docs"
                      label={t("ai.capRerankMaxDocs")}
                    >
                      <InputNumber
                        data-testid="model-rerank-max-docs"
                        style={{ width: "100%" }}
                        min={1}
                        step={1}
                      />
                    </Form.Item>
                  </Col>
                ) : null}
              </Row>
            </AiSection>
          ) : null}

          <AiParamEditor operation={operation} mode="defaults" />

          <Collapse
            ghost
            items={[
              {
                key: "advanced",
                label: t("ai.modelAdvanced"),
                children: (
                  <AiSection
                    title={t("ai.modelAdvanced")}
                    description={t("ai.modelAdvancedHint")}
                  >
                    <Form.Item
                      name="adapter_id"
                      label={t("ai.adapter")}
                      rules={[{ required: true }]}
                    >
                      <Select
                        showSearch
                        optionFilterProp="label"
                        data-testid="model-adapter"
                        options={adaptersForOperation(
                          operation ?? "chat",
                          watchedAdapterId,
                        ).map((id) => ({ value: id, label: id }))}
                        onChange={(nextAdapter: string) => {
                          form.setFieldsValue({
                            adapter_id: nextAdapter,
                            endpoint_path: endpointPathForAdapter(
                              nextAdapter,
                              operation ?? "chat",
                            ),
                          });
                        }}
                      />
                    </Form.Item>
                    <Form.Item
                      name="endpoint_path"
                      label={t("ai.endpointPath")}
                      rules={[{ required: true }]}
                    >
                      <Input data-testid="model-endpoint-path" />
                    </Form.Item>
                    <Form.Item name="conformance" label={t("ai.conformance")}>
                      <Select
                        options={[
                          { value: "unknown", label: t("ai.statusLabel.unknown") },
                          {
                            value: "contract_first",
                            label: t("ai.statusLabel.contractFirst"),
                          },
                          { value: "passed", label: t("ai.statusLabel.ready") },
                          { value: "failed", label: t("ai.statusLabel.failed") },
                        ]}
                      />
                    </Form.Item>
                    <Form.Item
                      name="billing_kind"
                      label={t("ai.billing")}
                      rules={[{ required: true }]}
                    >
                      <Radio.Group
                        options={(() => {
                          const kinds = billingKindsForOperation(operation ?? "chat");
                          const current = billingKind as BillingKind | undefined;
                          if (current && !kinds.includes(current)) {
                            kinds.push(current);
                          }
                          return kinds.map((kind) => ({
                            value: kind,
                            label: t(`ai.billingKind.${kind}`),
                          }));
                        })()}
                      />
                    </Form.Item>
                    {billingKind === "tokens" || billingKind === "hybrid" ? (
                      <div className="fa-ai-filter-grid">
                        <Form.Item name="input_per_million" label={t("ai.costIn")}>
                          <InputNumber style={{ width: "100%" }} min={0} />
                        </Form.Item>
                        <Form.Item name="output_per_million" label={t("ai.costOut")}>
                          <InputNumber style={{ width: "100%" }} min={0} />
                        </Form.Item>
                      </div>
                    ) : null}
                    {billingKind === "per_image" || billingKind === "hybrid" ? (
                      <Form.Item
                        name="price_per_image"
                        label={t("ai.pricePerImage")}
                      >
                        <InputNumber style={{ width: "100%" }} min={0} />
                      </Form.Item>
                    ) : null}
                    {billingKind === "per_second" || billingKind === "hybrid" ? (
                      <Form.Item
                        name="price_per_second"
                        label={t("ai.pricePerSecond")}
                      >
                        <InputNumber style={{ width: "100%" }} min={0} />
                      </Form.Item>
                    ) : null}
                    {billingKind === "per_character" || billingKind === "hybrid" ? (
                      <Form.Item
                        name="price_per_character"
                        label={t("ai.pricePerCharacter")}
                      >
                        <InputNumber style={{ width: "100%" }} min={0} />
                      </Form.Item>
                    ) : null}
                  </AiSection>
                ),
              },
            ]}
          />
        </Form>
      </Drawer>
    </AdminPage>
  );
}
