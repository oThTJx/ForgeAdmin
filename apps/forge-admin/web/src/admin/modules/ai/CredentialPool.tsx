import { PlusOutlined } from "@ant-design/icons";
import { DIALOG_WIDTHS } from "@/admin";
import { adminQueryKeys } from "@/admin/query/keys";
import { queryPolicy } from "@/admin/query/policies";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import {
  App,
  Button,
  Form,
  Input,
  InputNumber,
  Modal,
  Popconfirm,
  Space,
  Switch,
  Table,
  Tag,
  Typography,
} from "antd";
import { useState } from "react";
import { useTranslation } from "react-i18next";
import { aiAdminApi } from "./api";
import { invalidateAiConnectionTree } from "./query";
import type { AiCredentialView } from "./types";

type CredForm = {
  id: string;
  label: string;
  priority: number;
  weight: number;
  enabled: boolean;
  secret?: string;
};

type Props = {
  connectionId: string;
  rateLimitDefaults?: {
    requests_per_minute?: number;
    tokens_per_minute?: number;
    max_concurrency?: number;
  };
  rateLimitOverride?: {
    requests_per_minute?: number | null;
    tokens_per_minute?: number | null;
    max_concurrency?: number | null;
  };
};

export function CredentialPool({
  connectionId,
  rateLimitDefaults,
  rateLimitOverride,
}: Props) {
  const { t } = useTranslation();
  const { message } = App.useApp();
  const queryClient = useQueryClient();
  const [open, setOpen] = useState(false);
  const [rotateTarget, setRotateTarget] = useState<AiCredentialView | null>(null);
  const [form] = Form.useForm<CredForm>();

  const credsQuery = useQuery({
    queryKey: adminQueryKeys.ai.credentials(connectionId),
    queryFn: async () => {
      const res = await aiAdminApi.listCredentials(connectionId);
      return (res.items ?? []) as AiCredentialView[];
    },
    ...queryPolicy.page,
    enabled: Boolean(connectionId),
  });

  const saveMutation = useMutation({
    mutationFn: (body: CredForm) => {
      const duplicate = rows.some(
        (row) =>
          row.label.trim().toLowerCase() === body.label.trim().toLowerCase() &&
          row.id !== body.id,
      );
      if (duplicate) {
        return Promise.reject(new Error(t("ai.duplicateCredentialLabel")));
      }
      return aiAdminApi.upsertCredential(connectionId, {
        id: body.id,
        label: body.label,
        priority: body.priority,
        weight: body.weight,
        enabled: body.enabled,
        secret: body.secret || undefined,
      });
    },
    onSuccess: async () => {
      message.success(t("ai.saved"));
      setOpen(false);
      setRotateTarget(null);
      form.resetFields();
      await invalidateAiConnectionTree(queryClient, connectionId);
    },
    onError: (err: Error) => {
      message.error(err.message || t("ai.credentialSaveFail"));
    },
  });

  const disableMutation = useMutation({
    mutationFn: (row: AiCredentialView) =>
      aiAdminApi.upsertCredential(connectionId, {
        id: row.id,
        label: row.label,
        priority: row.priority,
        weight: row.weight,
        enabled: false,
      }),
    onSuccess: async () => {
      message.success(t("ai.saved"));
      await invalidateAiConnectionTree(queryClient, connectionId);
    },
  });

  const deleteMutation = useMutation({
    mutationFn: (id: string) => aiAdminApi.deleteCredential(connectionId, id),
    onSuccess: async () => {
      message.success(t("ai.saved"));
      await invalidateAiConnectionTree(queryClient, connectionId);
    },
  });

  const rows = credsQuery.data ?? [];
  const encoded = JSON.stringify(rows);
  const leaked =
    encoded.includes("sk-") ||
    /"secret"\s*:\s*"[^"]+"/i.test(encoded);

  return (
    <Space direction="vertical" style={{ width: "100%" }} size="middle">
      {leaked ? (
        <Typography.Text type="danger">{t("ai.secretLeak")}</Typography.Text>
      ) : null}
      <div>
        <Typography.Text type="secondary">{t("ai.rateLimitEffective")}</Typography.Text>
        <div data-testid="rate-limit-defaults">
          {t("ai.rateLimitDefaults")}: rpm=
          {rateLimitDefaults?.requests_per_minute ?? "—"} tpm=
          {rateLimitDefaults?.tokens_per_minute ?? "—"} conc=
          {rateLimitDefaults?.max_concurrency ?? "—"}
        </div>
        <div data-testid="rate-limit-overrides">
          {t("ai.rateLimitOverrides")}: rpm=
          {rateLimitOverride?.requests_per_minute ?? "—"} tpm=
          {rateLimitOverride?.tokens_per_minute ?? "—"} conc=
          {rateLimitOverride?.max_concurrency ?? "—"}
        </div>
      </div>
      <Button
        type="primary"
        icon={<PlusOutlined />}
        onClick={() => {
          setRotateTarget(null);
          form.setFieldsValue({
            id: `cred_${Date.now()}`,
            label: "",
            priority: 10,
            weight: 1,
            enabled: true,
            secret: "",
          });
          setOpen(true);
        }}
      >
        {t("ai.addCredential")}
      </Button>
      <Table
        rowKey="id"
        size="small"
        loading={credsQuery.isFetching}
        dataSource={rows}
        pagination={false}
        columns={[
          {
            title: t("ai.credentialLabel"),
            dataIndex: "label",
          },
          {
            title: t("ai.secretPresent"),
            dataIndex: "secret_present",
            render: (v: boolean) =>
              v ? <Tag color="green">{t("ai.configured")}</Tag> : <Tag>{t("ai.unset")}</Tag>,
          },
          {
            title: t("ai.priority"),
            dataIndex: "priority",
          },
          {
            title: t("ai.enabled"),
            dataIndex: "enabled",
            render: (v: boolean) => (v ? t("ai.enabled") : t("ai.disabled")),
          },
          {
            title: t("ai.cooldown"),
            key: "cooldown",
            render: (_: unknown, row: AiCredentialView) => (
              <span data-testid={`cooldown-${row.id}`}>
                {row.cooling_until
                  ? `${t("ai.coolingUntil")} ${row.cooling_until}`
                  : t("ai.healthy")}
                {row.last_rate_limit_reason
                  ? ` · ${row.last_rate_limit_reason}`
                  : ""}
              </span>
            ),
          },
          {
            title: t("ai.actions"),
            key: "actions",
            render: (_: unknown, row: AiCredentialView) => (
              <Space>
                <Button
                  size="small"
                  onClick={() => {
                    setRotateTarget(row);
                    form.setFieldsValue({
                      id: row.id,
                      label: row.label,
                      priority: row.priority,
                      weight: row.weight,
                      enabled: row.enabled,
                      secret: "",
                    });
                    setOpen(true);
                  }}
                >
                  {t("ai.rotateSecret")}
                </Button>
                {row.enabled ? (
                  <Button size="small" onClick={() => disableMutation.mutate(row)}>
                    {t("ai.disable")}
                  </Button>
                ) : null}
                <Popconfirm
                  title={t("ai.deleteCredentialConfirm")}
                  okText={t("ai.delete")}
                  onConfirm={() => deleteMutation.mutate(row.id)}
                >
                  <Button size="small" danger>
                    {t("ai.delete")}
                  </Button>
                </Popconfirm>
              </Space>
            ),
          },
        ]}
      />

      <Modal
        title={rotateTarget ? t("ai.rotateSecret") : t("ai.addCredential")}
        open={open}
        onCancel={() => {
          setOpen(false);
          setRotateTarget(null);
          form.resetFields();
        }}
        onOk={() => form.submit()}
        confirmLoading={saveMutation.isPending}
        width={DIALOG_WIDTHS.formModal}
        destroyOnHidden
      >
        <Form
          form={form}
          layout="vertical"
          onFinish={(values) => saveMutation.mutate(values)}
        >
          <Form.Item name="id" label="ID" rules={[{ required: true }]}>
            <Input disabled={Boolean(rotateTarget)} />
          </Form.Item>
          <Form.Item
            name="label"
            label={t("ai.credentialLabel")}
            rules={[{ required: true }]}
          >
            <Input />
          </Form.Item>
          <Form.Item name="priority" label={t("ai.priority")} rules={[{ required: true }]}>
            <InputNumber style={{ width: "100%" }} />
          </Form.Item>
          <Form.Item name="weight" label={t("ai.weight")} rules={[{ required: true }]}>
            <InputNumber style={{ width: "100%" }} min={1} />
          </Form.Item>
          <Form.Item name="enabled" label={t("ai.enabled")} valuePropName="checked">
            <Switch />
          </Form.Item>
          <Form.Item
            name="secret"
            label={t("ai.secret")}
            extra={rotateTarget ? t("ai.rotateSecretHint") : t("ai.secretHint")}
            rules={rotateTarget ? [] : [{ required: true, message: t("ai.secretRequired") }]}
          >
            <Input.Password placeholder={rotateTarget ? t("ai.leaveBlankKeep") : undefined} />
          </Form.Item>
        </Form>
      </Modal>
    </Space>
  );
}
