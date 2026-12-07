import { PlusOutlined, ReloadOutlined, StarOutlined } from "@ant-design/icons";
import {
  Button,
  Form,
  Input,
  InputNumber,
  Modal,
  Popconfirm,
  Select,
  Space,
  Switch,
  Table,
  Tag,
  Typography,
} from "antd";
import { useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { DIALOG_WIDTHS } from "@/admin";
import { AdminPage } from "@/components/AdminPage";
import type { AiModelRow } from "./types";
import { TableSkeleton } from "../../../components/skeletons";
import { useAiPolicy } from "./useAiPolicy";

export function ModelsPage() {
  const { t } = useTranslation();
  const { policy, loading, initialLoading, saving, reload, saveModels, saveRouting } = useAiPolicy();
  const [open, setOpen] = useState(false);
  const [editing, setEditing] = useState<AiModelRow | null>(null);
  const [form] = Form.useForm<AiModelRow>();

  const providerOptions = useMemo(
    () => (policy?.providers ?? []).map((p) => ({ label: p.name, value: p.name })),
    [policy?.providers],
  );

  const columns = useMemo(
    () => [
      {
        title: t("ai.modelId"),
        dataIndex: "id",
        key: "id",
        render: (v: string, row: AiModelRow) => (
          <Space>
            <Typography.Text code>{v}</Typography.Text>
            {policy?.default === row.id ? <Tag color="processing">{t("ai.default")}</Tag> : null}
          </Space>
        ),
      },
      {
        title: t("ai.providerName"),
        dataIndex: "provider",
        key: "provider",
      },
      {
        title: t("ai.capabilities"),
        key: "caps",
        render: (_: unknown, row: AiModelRow) => (
          <Space size={4} wrap>
            {row.tools ? <Tag>tools</Tag> : null}
            {row.json_schema ? <Tag>json</Tag> : null}
            {row.vision ? <Tag>vision</Tag> : null}
            {row.streaming ? <Tag>stream</Tag> : null}
          </Space>
        ),
      },
      {
        title: t("ai.contextWindow"),
        dataIndex: "context_window",
        key: "context_window",
        width: 110,
        render: (v: number) => v.toLocaleString(),
      },
      {
        title: t("ai.cost"),
        key: "cost",
        width: 140,
        render: (_: unknown, row: AiModelRow) => (
          <Typography.Text type="secondary">
            {row.cost_per_1k_input}/{row.cost_per_1k_output}
          </Typography.Text>
        ),
      },
      {
        title: t("common.operations"),
        key: "actions",
        width: 220,
        render: (_: unknown, row: AiModelRow) => (
          <Space>
            <Button
              type="link"
              size="small"
              icon={<StarOutlined />}
              disabled={policy?.default === row.id}
              onClick={async () => {
                if (!policy) return;
                await saveRouting({
                  default: row.id,
                  gateway_url: policy.gateway_url,
                  purposes: policy.purposes,
                  fallback: policy.fallback,
                  limits: policy.limits,
                });
              }}
            >
              {t("ai.setDefault")}
            </Button>
            <Button
              type="link"
              size="small"
              onClick={() => {
                setEditing(row);
                form.setFieldsValue(row);
                setOpen(true);
              }}
            >
              {t("common.edit")}
            </Button>
            <Popconfirm
              title={t("ai.removeModelConfirm")}
              okText={t("common.delete")}
              okButtonProps={{ danger: true }}
              onConfirm={async () => {
                if (!policy) return;
                const models = policy.models.filter((m) => m.id !== row.id);
                await saveModels(models);
                if (policy.default === row.id && models[0]) {
                  const purposes = { ...policy.purposes };
                  for (const [k, v] of Object.entries(purposes)) {
                    if (v === row.id) delete purposes[k];
                  }
                  const fallback = { ...policy.fallback };
                  for (const [k, list] of Object.entries(fallback)) {
                    fallback[k] = list.filter((id) => id !== row.id);
                  }
                  await saveRouting({
                    default: models[0].id,
                    gateway_url: policy.gateway_url,
                    purposes,
                    fallback,
                    limits: policy.limits,
                  });
                }
              }}
            >
              <Button type="link" size="small" danger>
                {t("common.delete")}
              </Button>
            </Popconfirm>
          </Space>
        ),
      },
    ],
    [form, policy, saveModels, saveRouting, t],
  );

  return (
    <AdminPage
      title={t("ai.modelsTitle")}
      subtitle={t("ai.modelsHint")}
      extra={
        <Space wrap>
          <Button icon={<ReloadOutlined />} onClick={() => void reload()}>
            {t("common.refresh")}
          </Button>
          <Button
            type="primary"
            icon={<PlusOutlined />}
            disabled={!providerOptions.length}
            onClick={() => {
              setEditing(null);
              form.resetFields();
              form.setFieldsValue({
                id: "",
                provider: providerOptions[0]?.value,
                tools: true,
                json_schema: true,
                vision: false,
                streaming: true,
                context_window: 128000,
                cost_per_1k_input: 0,
                cost_per_1k_output: 0,
              });
              setOpen(true);
            }}
          >
            {t("ai.addModel")}
          </Button>
        </Space>
      }
    >
      {initialLoading ? (
        <div className="fa-card fa-table-card">
          <TableSkeleton rows={6} columns={5} />
        </div>
      ) : (
      <div className="fa-card fa-table-card">
        <Table
          className="fa-protable"
          rowKey="id"
          loading={loading}
          dataSource={policy?.models ?? []}
          columns={columns}
          pagination={false}
        />
      </div>
      )}

      <Modal
        title={editing ? t("ai.editModel") : t("ai.addModel")}
        open={open}
        confirmLoading={saving}
        onCancel={() => setOpen(false)}
        okText={t("common.save")}
        cancelText={t("common.cancel")}
        forceRender
        width={DIALOG_WIDTHS.formModal}
        onOk={async () => {
          if (!policy) return;
          const values = await form.validateFields();
          const row: AiModelRow = {
            id: values.id.trim(),
            provider: values.provider,
            tools: !!values.tools,
            json_schema: !!values.json_schema,
            vision: !!values.vision,
            streaming: !!values.streaming,
            context_window: Number(values.context_window) || 0,
            cost_per_1k_input: Number(values.cost_per_1k_input) || 0,
            cost_per_1k_output: Number(values.cost_per_1k_output) || 0,
          };
          if (!editing && policy.models.some((m) => m.id === row.id)) {
            form.setFields([{ name: "id", errors: [t("ai.modelExists")] }]);
            return;
          }
          const models = editing
            ? policy.models.map((m) => (m.id === editing.id ? row : m))
            : [...policy.models, row];
          await saveModels(models);
          if (editing && editing.id !== row.id) {
            const purposes = Object.fromEntries(
              Object.entries(policy.purposes).map(([k, v]) => [k, v === editing.id ? row.id : v]),
            );
            const fallback = Object.fromEntries(
              Object.entries(policy.fallback).map(([k, list]) => [
                k,
                list.map((id) => (id === editing.id ? row.id : id)),
              ]),
            );
            await saveRouting({
              default: policy.default === editing.id ? row.id : (policy.default ?? row.id),
              gateway_url: policy.gateway_url,
              purposes,
              fallback,
              limits: policy.limits,
            });
          }
          setOpen(false);
        }}
      >
        <Form form={form} layout="vertical" style={{ marginTop: 8 }}>
          <Form.Item name="id" label={t("ai.modelId")} rules={[{ required: true }]}>
            <Input disabled={!!editing} placeholder="openai/gpt-4o-mini" />
          </Form.Item>
          <Form.Item name="provider" label={t("ai.providerName")} rules={[{ required: true }]}>
            <Select options={providerOptions} />
          </Form.Item>
          <Space wrap style={{ width: "100%", marginBottom: 12 }}>
            <Form.Item name="tools" label="tools" valuePropName="checked">
              <Switch />
            </Form.Item>
            <Form.Item name="json_schema" label="json_schema" valuePropName="checked">
              <Switch />
            </Form.Item>
            <Form.Item name="vision" label="vision" valuePropName="checked">
              <Switch />
            </Form.Item>
            <Form.Item name="streaming" label="streaming" valuePropName="checked">
              <Switch />
            </Form.Item>
          </Space>
          <Form.Item name="context_window" label={t("ai.contextWindow")}>
            <InputNumber min={0} style={{ width: "100%" }} />
          </Form.Item>
          <Space style={{ width: "100%" }} size="middle">
            <Form.Item name="cost_per_1k_input" label={t("ai.costIn")} style={{ flex: 1 }}>
              <InputNumber min={0} step={0.0001} style={{ width: "100%" }} />
            </Form.Item>
            <Form.Item name="cost_per_1k_output" label={t("ai.costOut")} style={{ flex: 1 }}>
              <InputNumber min={0} step={0.0001} style={{ width: "100%" }} />
            </Form.Item>
          </Space>
        </Form>
      </Modal>
    </AdminPage>
  );
}
