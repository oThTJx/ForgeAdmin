import { PlusOutlined, ReloadOutlined } from "@ant-design/icons";
import { DIALOG_WIDTHS } from "@/admin";
import { adminQueryKeys } from "@/admin/query/keys";
import { queryPolicy } from "@/admin/query/policies";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import {
  App,
  Button,
  Drawer,
  Form,
  Input,
  InputNumber,
  Modal,
  Select,
  Space,
  Switch,
  Table,
  Tag,
  Typography,
} from "antd";
import { useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { AdminPage } from "@/components/AdminPage";
import { aiAdminApi } from "./api";
import { CredentialPool } from "./CredentialPool";
import {
  AI_PRESETS,
  connectionDraftFromPreset,
  type AiPresetDraft,
} from "./presets";
import { invalidateAiConnectionTree, invalidateAiOverview } from "./query";
import type { AiConnection, AiRateLimitPolicy } from "./types";

type ConnForm = {
  id: string;
  preset_id?: string;
  display_name: string;
  base_url: string;
  enabled: boolean;
};

export function ConnectionsPage() {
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
    mutationFn: (body: AiRateLimitPolicy) => aiAdminApi.upsertRateLimitPolicy(body),
    onSuccess: async () => {
      message.success(t("ai.saved"));
      await Promise.all([
        queryClient.invalidateQueries({
          queryKey: adminQueryKeys.ai.rateLimitPolicies(),
        }),
        invalidateAiConnectionTree(queryClient, detail?.id),
      ]);
    },
  });

  const testMutation = useMutation({
    mutationFn: (id: string) => aiAdminApi.testConnection(id),
    onSuccess: () => message.success(t("ai.testOk")),
    onError: (err: Error) => message.error(err.message || t("ai.testFail")),
  });

  const rows = listQuery.data ?? [];
  const presetsById = useMemo(
    () => new Map(AI_PRESETS.map((p) => [p.id, p])),
    [],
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
    policiesQuery.data?.find((p) => p.id === detail?.id) ??
    policiesQuery.data?.find((p) => p.id === `${detail?.id}_rate`) ??
    undefined;

  return (
    <AdminPage
      title={t("ai.connectionsTitle")}
      subtitle={t("ai.connectionsHint")}
      extra={
        <Space>
          <Button
            icon={<ReloadOutlined />}
            onClick={() => void listQuery.refetch()}
            loading={listQuery.isFetching}
          >
            {t("ai.refresh")}
          </Button>
          <Select
            style={{ width: 220 }}
            placeholder={t("ai.presetQuickConnect")}
            options={AI_PRESETS.map((p) => ({
              value: p.id,
              label: p.display_name,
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
        </Space>
      }
    >
      <Table
        rowKey="id"
        loading={listQuery.isFetching}
        dataSource={rows}
        columns={[
          {
            title: "ID",
            dataIndex: "id",
            render: (v: string) => <Typography.Text code>{v}</Typography.Text>,
          },
          { title: t("ai.displayName"), dataIndex: "display_name" },
          { title: t("ai.baseUrl"), dataIndex: "base_url", ellipsis: true },
          {
            title: t("ai.preset"),
            dataIndex: "preset_id",
            render: (v?: string | null) => v ?? "—",
          },
          {
            title: t("ai.enabled"),
            dataIndex: "enabled",
            render: (v: boolean) =>
              v ? <Tag color="green">{t("ai.enabled")}</Tag> : <Tag>{t("ai.disabled")}</Tag>,
          },
          {
            title: t("ai.actions"),
            key: "actions",
            render: (_: unknown, row: AiConnection) => (
              <Space>
                <Button size="small" onClick={() => setDetail(row)}>
                  {t("ai.open")}
                </Button>
                <Button
                  size="small"
                  loading={testMutation.isPending}
                  onClick={() => testMutation.mutate(row.id)}
                >
                  {t("ai.test")}
                </Button>
              </Space>
            ),
          },
        ]}
      />

      <Modal
        title={t("ai.addConnection")}
        open={editorOpen}
        onCancel={() => {
          setEditorOpen(false);
          setDraftPreset(null);
          form.resetFields();
        }}
        onOk={() => form.submit()}
        confirmLoading={saveMutation.isPending}
        width={DIALOG_WIDTHS.formModal}
        destroyOnHidden
      >
        {draftPreset ? (
          <Typography.Paragraph type="secondary">
            {t("ai.presetDraftHint", { name: draftPreset.display_name })}
          </Typography.Paragraph>
        ) : null}
        <Form form={form} layout="vertical" onFinish={(v) => saveMutation.mutate(v)}>
          <Form.Item name="id" label="ID" rules={[{ required: true }]}>
            <Input />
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
          <Form.Item name="base_url" label={t("ai.baseUrl")} rules={[{ required: true }]}>
            <Input />
          </Form.Item>
          <Form.Item name="enabled" label={t("ai.enabled")} valuePropName="checked">
            <Switch />
          </Form.Item>
        </Form>
      </Modal>

      <Drawer
        title={detail ? `${t("ai.connectionsTitle")}: ${detail.id}` : ""}
        open={Boolean(detail)}
        onClose={() => setDetail(null)}
        width={DIALOG_WIDTHS.detailDrawer}
        destroyOnHidden
      >
        {detail ? (
          <Space direction="vertical" style={{ width: "100%" }} size="large">
            <Typography.Paragraph>
              {detail.display_name} · <Typography.Text code>{detail.base_url}</Typography.Text>
            </Typography.Paragraph>
            <CredentialPool
              connectionId={detail.id}
              rateLimitDefaults={activePreset?.rate_limit_defaults}
              rateLimitOverride={overridePolicy}
            />
            <Typography.Title level={5}>{t("ai.editRateLimitPolicy")}</Typography.Title>
            <Form
              form={policyForm}
              layout="inline"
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
                })
              }
            >
              <Form.Item name="id" hidden>
                <Input />
              </Form.Item>
              <Form.Item name="requests_per_minute" label="RPM">
                <InputNumber />
              </Form.Item>
              <Form.Item name="tokens_per_minute" label="TPM">
                <InputNumber />
              </Form.Item>
              <Form.Item name="max_concurrency" label="Conc">
                <InputNumber />
              </Form.Item>
              <Button type="primary" htmlType="submit" loading={policyMutation.isPending}>
                {t("ai.savePolicy")}
              </Button>
            </Form>
          </Space>
        ) : null}
      </Drawer>
    </AdminPage>
  );
}
