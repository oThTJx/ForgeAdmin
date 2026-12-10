import {
  DeploymentUnitOutlined,
  PlusOutlined,
  ReloadOutlined,
} from "@ant-design/icons";
import { DIALOG_WIDTHS } from "@/core/platform/dialogs";
import { adminQueryKeys } from "@/core/query/keys";
import { queryPolicy } from "@/core/query/policies";
import { AdminPage } from "@/ui/AdminPage";
import { responsiveTableCell } from "@/ui/responsiveTableCell";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import {
  App,
  Button,
  Drawer,
  Form,
  Input,
  InputNumber,
  Radio,
  Select,
  Switch,
  Table,
  Typography,
} from "antd";
import { useState } from "react";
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
import { aiAdminApi } from "../api";
import {
  AI_PRESETS,
  billingPayload,
  deploymentStatus,
  discoveryDraftsFromPreset,
  PRESET_ONLY_OPERATIONS,
  resolveDeploymentSaveId,
  SUPPORTED_OPERATIONS,
  type BillingKind,
  type SupportedOperation,
} from "../presets";
import { invalidateAiModels, invalidateAiOverview } from "../query";
import type { AiConnection, AiModelDeployment } from "../types";

type ModelForm = {
  id: string;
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
};

function defaultEndpoint(operation: string): { adapter_id: string; endpoint_path: string } {
  switch (operation) {
    case "embedding":
      return { adapter_id: "openai_embeddings", endpoint_path: "/embeddings" };
    case "rerank":
      return { adapter_id: "cohere_rerank", endpoint_path: "/rerank" };
    default:
      return { adapter_id: "openai_chat", endpoint_path: "/chat/completions" };
  }
}

function toDeployment(values: ModelForm): Record<string, unknown> {
  return {
    id: values.id,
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
    capabilities: {
      tools: values.operation === "chat",
      json_schema: values.operation === "chat",
      streaming: values.operation === "chat",
      vision: false,
      context_window: 128000,
      max_output_tokens: 8192,
    },
    billing: billingPayload(values.billing_kind, values),
    default_params: {},
    conformance: values.conformance,
  };
}

export default function ModelsPage() {
  const { t } = useTranslation();
  const { message } = App.useApp();
  const queryClient = useQueryClient();
  const [form] = Form.useForm<ModelForm>();
  const [open, setOpen] = useState(false);
  const [editingId, setEditingId] = useState<string | null>(null);
  const billingKind = Form.useWatch("billing_kind", form);
  const operation = Form.useWatch("operation", form);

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

  const saveMutation = useMutation({
    mutationFn: (body: Record<string, unknown>) => aiAdminApi.upsertModel(body as AiModelDeployment),
    onSuccess: async () => {
      message.success(t("ai.saved"));
      setOpen(false);
      setEditingId(null);
      form.resetFields();
      await Promise.all([
        invalidateAiModels(queryClient),
        invalidateAiOverview(queryClient),
      ]);
    },
    onError: (err: Error) => message.error(err.message),
  });

  const discoverMutation = useMutation({
    mutationFn: async (connection: AiConnection) => {
      const preset = AI_PRESETS.find((item) => item.id === connection.preset_id);
      const operations = (preset?.suggested_operations ?? ["chat"]).filter((op) =>
        (SUPPORTED_OPERATIONS as readonly string[]).includes(op),
      );
      const drafts = discoveryDraftsFromPreset(connection.id, operations);
      for (const draft of drafts) {
        await aiAdminApi.upsertModel({
          ...draft,
          endpoint: {
            adapter_id: "openai_chat",
            endpoint_path: "/chat/completions",
            method: "post",
          },
          billing: billingPayload("tokens", {}),
          capabilities: {},
        });
      }
      return drafts.length;
    },
    onSuccess: async (count) => {
      message.success(`${t("ai.discoveryDraftOnly")} (${count})`);
      await Promise.all([
        invalidateAiModels(queryClient),
        invalidateAiOverview(queryClient),
      ]);
    },
    onError: (err: Error) => message.error(err.message),
  });

  const openCreate = (seedOperation?: SupportedOperation) => {
    const nextOperation = seedOperation ?? "chat";
    const endpoint = defaultEndpoint(nextOperation);
    setEditingId(null);
    form.setFieldsValue({
      id: `model_${Date.now()}`,
      alias: "",
      connection_id: connectionsQuery.data?.[0]?.id,
      upstream_model: "",
      operation: nextOperation,
      enabled: true,
      adapter_id: endpoint.adapter_id,
      endpoint_path: endpoint.endpoint_path,
      billing_kind: "tokens",
      input_per_million: 0.15,
      output_per_million: 0.6,
      conformance: PRESET_ONLY_OPERATIONS.has(nextOperation) ? "contract_first" : "unknown",
    });
    setOpen(true);
  };

  const openEdit = (row: AiModelDeployment) => {
    setEditingId(row.id);
    form.setFieldsValue({
      id: row.id,
      alias: row.alias,
      connection_id: row.connection_id,
      upstream_model: row.upstream_model,
      operation: row.operation as SupportedOperation,
      enabled: row.enabled,
      adapter_id: String((row.endpoint as { adapter_id?: string } | undefined)?.adapter_id ?? ""),
      endpoint_path: String(
        (row.endpoint as { endpoint_path?: string } | undefined)?.endpoint_path ?? "",
      ),
      billing_kind: "tokens",
      conformance: row.conformance ?? "unknown",
    });
    setOpen(true);
  };

  const rows = modelsQuery.data ?? [];
  const readyCount = rows.filter(
    (row) => deploymentStatus(row.operation, row.conformance ?? "unknown") === "ready",
  ).length;
  const operationCount = new Set(rows.map((row) => row.operation)).size;
  const connectionName = (id: string) =>
    connectionsQuery.data?.find((connection) => connection.id === id)?.display_name ?? id;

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
            {t("ai.refresh")}
          </Button>
          <Button
            loading={discoverMutation.isPending}
            disabled={!connectionsQuery.data?.length}
            onClick={() => {
              const connection = connectionsQuery.data?.[0];
              if (connection) discoverMutation.mutate(connection);
            }}
          >
            {t("ai.discoverDrafts")}
          </Button>
          <Button type="primary" icon={<PlusOutlined />} onClick={() => openCreate()}>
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
                meta={<AiStatusTag status={row.enabled ? "enabled" : "disabled"} />}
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
                status={deploymentStatus(row.operation, row.conformance ?? "unknown")}
                testId={`status-${row.id}`}
              />
            ),
          },
          {
            title: t("ai.actions"),
            key: "actions",
            onCell: responsiveTableCell(t("ai.actions")),
            render: (_: unknown, row: AiModelDeployment) => (
              <Button size="small" onClick={() => openEdit(row)}>
                {t("ai.edit")}
              </Button>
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
        width={DIALOG_WIDTHS.formDrawerWide}
        destroyOnHidden
        extra={
          <Button type="primary" loading={saveMutation.isPending} onClick={() => form.submit()}>
            {t("ai.save")}
          </Button>
        }
      >
        <Form
          form={form}
          layout="vertical"
          onFinish={(values) => {
            const previous = rows.find((row) => row.id === editingId)?.operation;
            const id = resolveDeploymentSaveId(
              editingId,
              values.id,
              values.operation,
              previous,
            );
            saveMutation.mutate(toDeployment({ ...values, id }));
          }}
         requiredMark="optional">
          <AiSection title={t("ai.sectionIdentity")} description={t("ai.sectionIdentityHint")}>
            <Form.Item name="id" label="ID" rules={[{ required: true }]}>
              <Input disabled={Boolean(editingId)} />
            </Form.Item>
            <Form.Item name="alias" label={t("ai.alias")} rules={[{ required: true }]}>
              <Input data-testid="model-alias" />
            </Form.Item>
            <Form.Item name="enabled" label={t("ai.enabled")} valuePropName="checked">
              <Switch />
            </Form.Item>
          </AiSection>
          <AiSection title={t("ai.sectionRouting")} description={t("ai.sectionRoutingHint")}>
            <Form.Item
              name="upstream_model"
              label={t("ai.upstreamModel")}
              rules={[{ required: true }]}
            >
              <Input data-testid="model-upstream" />
            </Form.Item>
            <Form.Item
              name="connection_id"
              label={t("ai.connection")}
              rules={[{ required: true }]}
            >
              <Select
                options={(connectionsQuery.data ?? []).map((connection) => ({
                  value: connection.id,
                  label: connection.display_name || connection.id,
                }))}
              />
            </Form.Item>
            <Form.Item
              name="operation"
              label={t("ai.operation")}
              rules={[{ required: true }]}
              extra={t("ai.oneOperationHint")}
            >
              <Select
                options={SUPPORTED_OPERATIONS.map((op) => ({
                  value: op,
                  label: t(`ai.operationLabel.${op}`),
                }))}
                onChange={(nextOperation: SupportedOperation) => {
                  const endpoint = defaultEndpoint(nextOperation);
                  form.setFieldsValue({
                    adapter_id: endpoint.adapter_id,
                    endpoint_path: endpoint.endpoint_path,
                    conformance: PRESET_ONLY_OPERATIONS.has(nextOperation)
                      ? "contract_first"
                      : "unknown",
                  });
                }}
              />
            </Form.Item>
            <Form.Item name="adapter_id" label={t("ai.adapter")} rules={[{ required: true }]}>
              <Input />
            </Form.Item>
            <Form.Item
              name="endpoint_path"
              label={t("ai.endpointPath")}
              rules={[{ required: true }]}
            >
              <Input />
            </Form.Item>
          </AiSection>
          <AiSection
            title={t("ai.sectionCapabilities")}
            description={t("ai.sectionCapabilitiesHint")}
          >
            <Form.Item name="conformance" label={t("ai.conformance")}>
              <Select
                options={[
                  { value: "unknown", label: t("ai.statusLabel.unknown") },
                  { value: "contract_first", label: t("ai.statusLabel.contractFirst") },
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
                options={[
                  { value: "tokens", label: t("ai.operationLabel.chat") },
                  { value: "per_image", label: t("ai.operationLabel.image_generation") },
                  { value: "per_second", label: t("ai.operationLabel.video_generation") },
                  { value: "per_character", label: t("ai.operationLabel.translation") },
                  { value: "hybrid", label: t("ai.billingHybrid") },
                ]}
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
            {billingKind === "per_image" ? (
              <Form.Item name="price_per_image" label={t("ai.pricePerImage")}>
                <InputNumber style={{ width: "100%" }} min={0} />
              </Form.Item>
            ) : null}
            {billingKind === "per_second" ? (
              <Form.Item name="price_per_second" label={t("ai.pricePerSecond")}>
                <InputNumber style={{ width: "100%" }} min={0} />
              </Form.Item>
            ) : null}
            {billingKind === "per_character" ? (
              <Form.Item name="price_per_character" label={t("ai.pricePerCharacter")}>
                <InputNumber style={{ width: "100%" }} min={0} />
              </Form.Item>
            ) : null}
            {operation && PRESET_ONLY_OPERATIONS.has(operation) ? (
              <Typography.Paragraph type="secondary">
                {t("ai.presetOnlyStatusHint")}
              </Typography.Paragraph>
            ) : null}
          </AiSection>
        </Form>
      </Drawer>
    </AdminPage>
  );
}
