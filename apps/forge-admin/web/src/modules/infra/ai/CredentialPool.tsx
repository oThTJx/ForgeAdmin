import { PlusOutlined } from "@ant-design/icons";
import { DIALOG_WIDTHS } from "@/core/platform/dialogs";
import { adminQueryKeys } from "@/core/query/keys";
import { queryPolicy } from "@/core/query/policies";
import { responsiveTableCell } from "@/ui/responsiveTableCell";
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
  Tooltip,
} from "antd";
import { useState } from "react";
import { useTranslation } from "react-i18next";
import { aiAdminApi } from "./api";
import { AiEmptyState, AiEntityIdentity, AiStatusTag } from "./AiUi";
import { invalidateAiConnectionTree } from "./query";
import type { AiCredentialView } from "./types";

type CredForm = {
  label: string;
  priority: number;
  weight: number;
  enabled: boolean;
  secret?: string;
};

function newCredentialId(): string {
  return `cred_${crypto.randomUUID().replaceAll("-", "").slice(0, 12)}`;
}

export function CredentialPool({
  connectionId,
  readOnly = false,
}: {
  connectionId: string;
  readOnly?: boolean;
}) {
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
      return res.items;
    },
    ...queryPolicy.page,
    enabled: Boolean(connectionId),
  });

  const saveMutation = useMutation({
    mutationFn: (body: CredForm) => {
      const duplicate = rows.some(
        (row) =>
          row.label.trim().toLowerCase() === body.label.trim().toLowerCase() &&
          row.id !== rotateTarget?.id,
      );
      if (duplicate) {
        return Promise.reject(new Error(t("ai.duplicateCredentialLabel")));
      }
      return aiAdminApi.upsertCredential(connectionId, {
        id: rotateTarget?.id ?? newCredentialId(),
        label: body.label,
        priority: body.priority,
        weight: body.weight,
        enabled: body.enabled,
        secret: body.secret || undefined,
      });
    },
    onSuccess: async () => {
      message.success(t("common.saved"));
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
      message.success(t("common.saved"));
      await invalidateAiConnectionTree(queryClient, connectionId);
    },
  });

  const deleteMutation = useMutation({
    mutationFn: (id: string) => aiAdminApi.deleteCredential(connectionId, id),
    onSuccess: async () => {
      message.success(t("common.saved"));
      await invalidateAiConnectionTree(queryClient, connectionId);
    },
  });

  const rows = credsQuery.data ?? [];

  return (
    <Space orientation="vertical" style={{ width: "100%" }} size="middle">
      <Button
        type="primary"
        icon={<PlusOutlined />}
        disabled={readOnly}
        onClick={() => {
          setRotateTarget(null);
          form.setFieldsValue({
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
        className="fa-responsive-table fa-ai-credentials-table"
        rowKey="id"
        size="small"
        tableLayout="fixed"
        loading={credsQuery.isFetching}
        dataSource={rows}
        pagination={false}
        locale={{
          emptyText: (
            <AiEmptyState
              title={t("ai.emptyCredentialsTitle")}
              description={t("ai.emptyCredentialsBody")}
            />
          ),
        }}
        columns={[
          {
            title: t("ai.credentialLabel"),
            dataIndex: "label",
            width: 200,
            onCell: responsiveTableCell(t("ai.credentialLabel")),
            render: (value: string, row: AiCredentialView) => (
              <AiEntityIdentity
                title={value}
                meta={
                  <Space size={4}>
                    <AiStatusTag
                      status={row.enabled ? "enabled" : "disabled"}
                    />
                    <Tag color={row.secret_present ? "green" : undefined}>
                      {row.secret_present ? t("ai.secretPresent") : t("ai.unset")}
                    </Tag>
                  </Space>
                }
              />
            ),
          },
          {
            title: t("ai.schedule"),
            key: "schedule",
            width: 100,
            onCell: responsiveTableCell(t("ai.schedule")),
            render: (_: unknown, row: AiCredentialView) => (
              <Space size={4}>
                <Tooltip title={t("ai.priority")}>
                  <Tag>P{row.priority}</Tag>
                </Tooltip>
                <Tooltip title={t("ai.weight")}>
                  <Tag>W{row.weight}</Tag>
                </Tooltip>
              </Space>
            ),
          },
          {
            title: t("ai.health"),
            key: "health",
            width: 140,
            onCell: responsiveTableCell(t("ai.health")),
            render: (_: unknown, row: AiCredentialView) => {
              if (row.health === "cooling") {
                const until = row.cooling_until_unix_ms
                  ? new Date(row.cooling_until_unix_ms).toLocaleString()
                  : "—";
                return (
                  <Tag color="warning" data-testid={`health-${row.id}`}>
                    {t("ai.coolingUntil")} {until}
                  </Tag>
                );
              }
              if (row.health === "failed") {
                return (
                  <Tag color="error" data-testid={`health-${row.id}`}>
                    {t("ai.statusLabel.failed")}
                    {row.last_rate_limit_reason ? ` · ${row.last_rate_limit_reason}` : ""}
                  </Tag>
                );
              }
              if (row.health === "disabled") {
                return (
                  <Tag data-testid={`health-${row.id}`}>
                    {t("ai.statusLabel.disabled")}
                  </Tag>
                );
              }
              if (row.health === "healthy") {
                return (
                  <Tag color="success" data-testid={`health-${row.id}`}>
                    {t("ai.healthy")}
                  </Tag>
                );
              }
              return <span data-testid={`health-${row.id}`}>—</span>;
            },
          },
          {
            title: t("common.operations"),
            key: "actions",
            width: 170,
            onCell: responsiveTableCell(t("common.operations")),
            render: (_: unknown, row: AiCredentialView) =>
              readOnly ? (
                <span>—</span>
              ) : (
              <Space>
                <Button
                  type="link"
                  size="small"
                  onClick={() => {
                    setRotateTarget(row);
                    form.setFieldsValue({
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
                  <Button
                    type="link"
                    size="small"
                    onClick={() => disableMutation.mutate(row)}
                  >
                    {t("ai.disable")}
                  </Button>
                ) : null}
                <Popconfirm
                  title={t("ai.deleteCredentialConfirm")}
                  okText={t("common.delete")}
                  onConfirm={() => deleteMutation.mutate(row.id)}
                >
                  <Button type="link" size="small" danger>
                    {t("common.delete")}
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
        okText={t("common.save")}
        cancelText={t("common.cancel")}
        width={DIALOG_WIDTHS.formModal}
        forceRender
      >
        <Form
          form={form}
          layout="vertical"
          onFinish={(values) => saveMutation.mutate(values)}
          requiredMark="optional"
        >
          <div className="fa-form-grid">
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
          </div>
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
