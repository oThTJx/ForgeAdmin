import { PlusOutlined, ReloadOutlined, ThunderboltOutlined, UndoOutlined } from "@ant-design/icons";
import {
  App,
  Button,
  Form,
  Input,
  Modal,
  Popconfirm,
  Space,
  Table,
  Tag,
  Typography,
} from "antd";
import { useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { DIALOG_WIDTHS } from "@/admin";
import { AdminPage } from "@/components/AdminPage";
import { adminApi } from "@/forge-client";
import type { AiProviderRow } from "./types";
import { TableSkeleton } from "../../../components/skeletons";
import { useAiPolicy } from "./useAiPolicy";

type ProviderForm = {
  name: string;
  base_url: string;
  api_key_env: string;
  gateway_url?: string;
  api_key?: string;
};

export function ProvidersPage() {
  const { t } = useTranslation();
  const { message } = App.useApp();
  const { policy, loading, initialLoading, saving, reload, saveProviders, reset } = useAiPolicy();
  const [open, setOpen] = useState(false);
  const [editing, setEditing] = useState<AiProviderRow | null>(null);
  const [form] = Form.useForm<ProviderForm>();
  const [testing, setTesting] = useState<string | null>(null);

  const providers = policy?.providers ?? [];

  const columns = useMemo(
    () => [
      {
        title: t("ai.providerName"),
        dataIndex: "name",
        key: "name",
        render: (v: string) => <Typography.Text code>{v}</Typography.Text>,
      },
      {
        title: t("ai.baseUrl"),
        dataIndex: "base_url",
        key: "base_url",
        ellipsis: true,
      },
      {
        title: t("ai.apiKeyEnv"),
        dataIndex: "api_key_env",
        key: "api_key_env",
        render: (v: string) => <Typography.Text type="secondary">{v}</Typography.Text>,
      },
      {
        title: t("ai.apiKey"),
        key: "key",
        width: 120,
        render: (_: unknown, row: AiProviderRow) =>
          row.api_key_configured ? (
            <Tag color="success">{t("ai.configured")}</Tag>
          ) : (
            <Tag>{t("ai.unset")}</Tag>
          ),
      },
      {
        title: t("common.operations"),
        key: "actions",
        width: 240,
        render: (_: unknown, row: AiProviderRow) => (
          <Space wrap>
            <Button
              type="link"
              size="small"
              onClick={() => {
                setEditing(row);
                form.setFieldsValue({
                  name: row.name,
                  base_url: row.base_url,
                  api_key_env: row.api_key_env,
                  gateway_url: row.gateway_url ?? undefined,
                  api_key: undefined,
                });
                setOpen(true);
              }}
            >
              {t("common.edit")}
            </Button>
            <Button
              type="link"
              size="small"
              icon={<ThunderboltOutlined />}
              loading={testing === row.name}
              onClick={async () => {
                setTesting(row.name);
                try {
                  const res = await adminApi.ai.testProvider(row.name);
                  if (res.ok) message.success(t("ai.testOk"));
                  else message.error(res.error || t("ai.testFail"));
                } catch (e) {
                  message.error(e instanceof Error ? e.message : String(e));
                } finally {
                  setTesting(null);
                }
              }}
            >
              {t("ai.test")}
            </Button>
            <Popconfirm
              title={t("ai.removeProviderConfirm")}
              okText={t("common.delete")}
              okButtonProps={{ danger: true }}
              onConfirm={async () => {
                if (!policy) return;
                const next = policy.providers.filter((p) => p.name !== row.name);
                await saveProviders(next);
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
    [form, message, policy, saveProviders, t, testing],
  );

  return (
    <AdminPage
      title={t("ai.providersTitle")}
      subtitle={
        policy
          ? `${t("ai.providersHint")} · ${t("ai.sourceHint", { source: policy.source })}`
          : t("ai.providersHint")
      }
      extra={
        <Space wrap>
          <Button icon={<ReloadOutlined />} onClick={() => void reload()}>
            {t("common.refresh")}
          </Button>
          <Popconfirm
            title={t("ai.resetConfirm")}
            okText={t("ai.reset")}
            okButtonProps={{ danger: true }}
            onConfirm={() => void reset()}
          >
            <Button icon={<UndoOutlined />} loading={saving}>
              {t("ai.reset")}
            </Button>
          </Popconfirm>
          <Button
            type="primary"
            icon={<PlusOutlined />}
            onClick={() => {
              setEditing(null);
              form.resetFields();
              form.setFieldsValue({
                name: "",
                base_url: "https://api.openai.com/v1",
                api_key_env: "OPENAI_API_KEY",
              });
              setOpen(true);
            }}
          >
            {t("ai.addProvider")}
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
          rowKey="name"
          loading={loading}
          dataSource={providers}
          columns={columns}
          pagination={false}
        />
      </div>
      )}

      <Modal
        title={editing ? t("ai.editProvider") : t("ai.addProvider")}
        open={open}
        width={DIALOG_WIDTHS.smallModal}
        confirmLoading={saving}
        okText={t("common.save")}
        cancelText={t("common.cancel")}
        onCancel={() => setOpen(false)}
        forceRender
        onOk={async () => {
          if (!policy) return;
          const values = await form.validateFields();
          const row: AiProviderRow = {
            name: values.name.trim(),
            base_url: values.base_url.trim(),
            api_key_env: values.api_key_env.trim(),
            gateway_url: values.gateway_url?.trim() || null,
          };
          if (!editing && policy.providers.some((p) => p.name === row.name)) {
            message.error(t("ai.providerExists"));
            return;
          }
          const nextProviders = editing
            ? policy.providers.map((p) => (p.name === editing.name ? row : p))
            : [...policy.providers, row];
          const secrets: Record<string, string | null> = {};
          if (values.api_key !== undefined && values.api_key !== "") {
            secrets[row.name] = values.api_key;
          }
          await saveProviders(nextProviders, Object.keys(secrets).length ? secrets : undefined);
          setOpen(false);
        }}
      >
        <Form form={form} layout="vertical" style={{ marginTop: 8 }}>
          <Form.Item name="name" label={t("ai.providerName")} rules={[{ required: true }]}>
            <Input disabled={!!editing} placeholder="openai" />
          </Form.Item>
          <Form.Item name="base_url" label={t("ai.baseUrl")} rules={[{ required: true }]}>
            <Input placeholder="https://api.openai.com/v1" />
          </Form.Item>
          <Form.Item name="api_key_env" label={t("ai.apiKeyEnv")} rules={[{ required: true }]}>
            <Input placeholder="OPENAI_API_KEY" />
          </Form.Item>
          <Form.Item name="gateway_url" label={t("ai.gatewayUrl")}>
            <Input placeholder="optional" allowClear />
          </Form.Item>
          <Form.Item name="api_key" label={t("ai.apiKey")} extra={t("ai.secretHint")}>
            <Input.Password placeholder="sk-..." autoComplete="new-password" />
          </Form.Item>
        </Form>
      </Modal>
    </AdminPage>
  );
}
