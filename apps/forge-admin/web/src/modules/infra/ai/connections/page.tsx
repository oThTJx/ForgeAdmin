import { ApiOutlined, PlusOutlined, ReloadOutlined } from "@ant-design/icons";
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
  Select,
  Space,
  Switch,
  Table,
  Typography,
} from "antd";
import { useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import {
  AiCodeValue,
  AiDataSurface,
  AiEmptyState,
  AiEntityIdentity,
  AiPageToolbar,
  AiSection,
  AiStatusTag,
  AiWorkspaceSummary,
} from "../AiUi";
import { aiAdminApi } from "../api";
import { CredentialPool } from "../CredentialPool";
import {
  connectionDraftFromPreset,
  toPresetDraft,
  type AiPresetDraft,
} from "../presets";
import { invalidateAiConnectionTree, invalidateAiOverview } from "../query";
import type { AiConnection, AiRateLimitPolicy, AiRateLimitPolicyInput } from "../types";

type ConnForm = {
  id: string;
  preset_id?: string;
  display_name: string;
  base_url: string;
  enabled: boolean;
};

export default function ConnectionsPage() {
  const { t } = useTranslation();
  const { message } = App.useApp();
  const queryClient = useQueryClient();
  const [form] = Form.useForm<ConnForm>();
  const [policyForm] = Form.useForm<AiRateLimitPolicy>();
  const [editorOpen, setEditorOpen] = useState(false);
  const [detail, setDetail] = useState<AiConnection | null>(null);
  const [draftPreset, setDraftPreset] = useState<AiPresetDraft | null>(null);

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

  const saveMutation = useMutation({
    mutationFn: (body: ConnForm) => aiAdminApi.upsertConnection(body),
    onSuccess: async () => {
      message.success(t("ai.saved"));
      setEditorOpen(false);
      form.resetFields();
      setDraftPreset(null);
      await Promise.all([
        invalidateAiConnectionTree(queryClient),
        invalidateAiOverview(queryClient),
      ]);
    },
    onError: (err: Error) => message.error(err.message),
  });

  const policyMutation = useMutation({
    mutationFn: (body: AiRateLimitPolicyInput) => aiAdminApi.upsertRateLimitPolicy(body),
    onSuccess: async () => {
      message.success(t("ai.saved"));
      await Promise.all([
        queryClient.invalidateQueries({
          queryKey: adminQueryKeys.ai.rateLimitPolicies(),
        }),
        invalidateAiConnectionTree(queryClient, detail?.id),
      ]);
    },
    onError: (err: Error) => message.error(err.message),
  });

  const testMutation = useMutation({
    mutationFn: (id: string) => aiAdminApi.testConnection(id),
    onSuccess: (res) => {
      if (!res.egress.ok) {
        message.error(t("ai.testEgressFail"));
        return;
      }
      if (res.authentication.skipped) {
        message.success(t("ai.testEgressOkSkippedAuth"));
        return;
      }
      message.info(t("ai.testSkipped"));
    },
    onError: (err: Error) => message.error(err.message || t("ai.testFail")),
  });

  const rows = listQuery.data ?? [];
  const presets = presetsQuery.data;
  const presetsById = useMemo(
    () => new Map((presets ?? []).map((preset) => [preset.id, preset])),
    [presets],
  );

  const openPresetDraft = (preset: AiPresetDraft) => {
    const draft = connectionDraftFromPreset(preset);
    setDraftPreset(preset);
    form.setFieldsValue(draft);
    setEditorOpen(true);
  };

  const activePreset =
    draftPreset ??
    (detail?.preset_id ? presetsById.get(detail.preset_id) ?? null : null);
  const overridePolicy =
    policiesQuery.data?.find((policy) => policy.id === detail?.id) ??
    policiesQuery.data?.find((policy) => policy.id === `${detail?.id}_rate`);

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
          <Select
            className="fa-ai-toolbar-select"
            placeholder={t("ai.presetQuickConnect")}
            loading={presetsQuery.isFetching}
            options={(presets ?? []).map((preset) => ({
              value: preset.id,
              label: preset.display_name,
            }))}
            onSelect={(id) => {
              const preset = presetsById.get(id);
              if (preset) openPresetDraft(preset);
            }}
            allowClear
          />
          <Button
            type="primary"
            icon={<PlusOutlined />}
            onClick={() => {
              setDraftPreset(null);
              form.setFieldsValue({
                id: "",
                display_name: "",
                base_url: "",
                enabled: true,
              });
              setEditorOpen(true);
            }}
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
              label: t("ai.metric.presets"),
              value: presets?.length ?? 0,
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
                    <Button type="primary" onClick={() => setEditorOpen(true)}>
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
            title: t("ai.preset"),
            dataIndex: "preset_id",
            onCell: responsiveTableCell(t("ai.preset")),
            render: (value?: string | null) =>
              value ? presetsById.get(value)?.display_name ?? value : "—",
          },
          {
            title: t("ai.baseUrl"),
            dataIndex: "base_url",
            ellipsis: true,
            onCell: responsiveTableCell(t("ai.baseUrl")),
            render: (value: string) => <AiCodeValue title={value}>{value || "—"}</AiCodeValue>,
          },
          {
            title: t("ai.actions"),
            key: "actions",
            onCell: responsiveTableCell(t("ai.actions")),
            render: (_: unknown, row: AiConnection) => (
              <Space>
                <Button size="small" onClick={() => setDetail(row)}>
                  {t("ai.open")}
                </Button>
                <Button
                  size="small"
                  loading={testMutation.isPending && testMutation.variables === row.id}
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

      <Drawer
        title={draftPreset ? t("ai.presetQuickConnect") : t("ai.addConnection")}
        open={editorOpen}
        onClose={() => {
          setEditorOpen(false);
          setDraftPreset(null);
          form.resetFields();
        }}
        size={DIALOG_WIDTHS.formDrawer}
        destroyOnHidden
        extra={
          <Button type="primary" loading={saveMutation.isPending} onClick={() => form.submit()}>
            {t("ai.save")}
          </Button>
        }
      >
        {draftPreset ? (
          <AiSection
            title={draftPreset.display_name}
            description={t("ai.presetDraftHint", { name: draftPreset.display_name })}
          >
            <Typography.Text type="secondary">
              {t("ai.rateLimitDefaults")}:{" "}
              {draftPreset.rate_limit_defaults.requests_per_minute ?? "—"} RPM
            </Typography.Text>
          </AiSection>
        ) : null}
        <Form form={form} layout="vertical" onFinish={(values) => saveMutation.mutate(values)} requiredMark="optional">
          <AiSection title={t("ai.sectionIdentity")} description={t("ai.sectionIdentityHint")}>
            <Form.Item name="id" label="ID" rules={[{ required: true }]}>
              <Input disabled={Boolean(draftPreset)} />
            </Form.Item>
            <Form.Item name="preset_id" label={t("ai.preset")} hidden>
              <Input />
            </Form.Item>
            <Form.Item
              name="display_name"
              label={t("ai.displayName")}
              rules={[{ required: true }]}
            >
              <Input />
            </Form.Item>
            <Form.Item
              name="base_url"
              label={t("ai.baseUrl")}
              rules={[{ required: true }]}
            >
              <Input inputMode="url" />
            </Form.Item>
            <Form.Item name="enabled" label={t("ai.enabled")} valuePropName="checked">
              <Switch />
            </Form.Item>
          </AiSection>
        </Form>
      </Drawer>

      <Drawer
        title={detail ? detail.display_name : ""}
        open={Boolean(detail)}
        onClose={() => setDetail(null)}
        size={DIALOG_WIDTHS.detailDrawer}
        destroyOnHidden
      >
        {detail ? (
          <Space orientation="vertical" style={{ width: "100%" }} size="large">
            <div className="fa-ai-detail-summary">
              <div className="fa-ai-detail-stat">
                <span>{t("ai.provider")}</span>
                <strong>
                  {(detail.preset_id && presetsById.get(detail.preset_id)?.display_name) ??
                    detail.preset_id ??
                    "—"}
                </strong>
              </div>
              <div className="fa-ai-detail-stat">
                <span>ID</span>
                <strong>{detail.id}</strong>
              </div>
              <div className="fa-ai-detail-stat">
                <span>{t("ai.status")}</span>
                <strong>
                  <AiStatusTag
                    status={detail.enabled ? "enabled" : "disabled"}
                    text={detail.enabled ? t("ai.enabled") : t("ai.disabled")}
                  />
                </strong>
              </div>
            </div>
            <AiSection
              title={t("ai.sectionCredentials")}
              description={t("ai.sectionCredentialsHint")}
            >
              <CredentialPool
                connectionId={detail.id}
                rateLimitDefaults={activePreset?.rate_limit_defaults}
                rateLimitOverride={overridePolicy}
              />
            </AiSection>
            <AiSection
              title={t("ai.editRateLimitPolicy")}
              description={t("ai.sectionRateLimitsHint")}
            >
              <Form
                form={policyForm}
                layout="vertical"
                initialValues={{
                  id: `${detail.id}_rate`,
                  requests_per_minute: overridePolicy?.requests_per_minute ?? undefined,
                  tokens_per_minute: overridePolicy?.tokens_per_minute ?? undefined,
                  max_concurrency: overridePolicy?.max_concurrency ?? undefined,
                }}
                onFinish={(values) =>
                  policyMutation.mutate({
                    id: values.id || `${detail.id}_rate`,
                    requests_per_minute: values.requests_per_minute ?? null,
                    tokens_per_minute: values.tokens_per_minute ?? null,
                    max_concurrency: values.max_concurrency ?? null,
                    expected_version: overridePolicy?.version,
                  })
                }
               requiredMark="optional">
                <Form.Item name="id" hidden>
                  <Input />
                </Form.Item>
                <div className="fa-ai-filter-grid">
                  <Form.Item name="requests_per_minute" label="RPM">
                    <InputNumber style={{ width: "100%" }} min={1} />
                  </Form.Item>
                  <Form.Item name="tokens_per_minute" label="TPM">
                    <InputNumber style={{ width: "100%" }} min={1} />
                  </Form.Item>
                  <Form.Item name="max_concurrency" label={t("ai.concurrency")}>
                    <InputNumber style={{ width: "100%" }} min={1} />
                  </Form.Item>
                </div>
                <Button
                  type="primary"
                  htmlType="submit"
                  loading={policyMutation.isPending}
                  style={{ marginTop: 12 }}
                >
                  {t("ai.savePolicy")}
                </Button>
              </Form>
            </AiSection>
          </Space>
        ) : null}
      </Drawer>
    </AdminPage>
  );
}
