import { PlusOutlined, ReloadOutlined } from "@ant-design/icons";
import { useIdentity } from "@/core/auth/identity";
import { DIALOG_WIDTHS } from "@/core/platform/dialogs";
import { hasPermission } from "@/core/resources/resource-registry";
import { adminQueryKeys } from "@/core/query/keys";
import { queryPolicy } from "@/core/query/policies";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { App, Button, Form, Input, Modal, Popconfirm, Select, Space, Table } from "antd";
import { useState } from "react";
import { useTranslation } from "react-i18next";
import { AdminPage } from "@/ui/AdminPage";
import { AdminState } from "@/ui/AdminState";
import { adminApi } from "@/runtime/forge-client";
import { ListSurfacePending } from "@/ui/list-surface";
import { tableLoading } from "@/runtime/table-loading";

type SuppressionRow = {
  id: string;
  channel: string;
  address: string;
  reason?: string | null;
};

export default function MessagingSuppressionsPage() {
  const { t } = useTranslation();
  const { message } = App.useApp();
  const queryClient = useQueryClient();
  const { data: identity } = useIdentity<{ permissions?: string[] }>();
  const permissions = identity?.permissions ?? [];
  const allowManage = hasPermission(permissions, "messaging.suppression", "manage");
  const [open, setOpen] = useState(false);
  const [saving, setSaving] = useState(false);
  const [form] = Form.useForm<{ channel: string; address: string; reason?: string }>();

  const resource = useQuery({
    queryKey: adminQueryKeys.messaging.suppressions(),
    queryFn: () => adminApi.messagingSuppressions({ start: 0, limit: 200 }),
    ...queryPolicy.page,
  });
  const rows = (resource.data?.data ?? []) as SuppressionRow[];
  const hasRows = rows.length > 0;

  const refresh = async () => {
    await queryClient.invalidateQueries({
      queryKey: adminQueryKeys.messaging.suppressions(),
    });
  };

  const add = async () => {
    const values = await form.validateFields();
    setSaving(true);
    try {
      await adminApi.addMessagingSuppression({
        channel: values.channel,
        address: values.address,
        reason: values.reason || undefined,
      });
      message.success(t("messaging.suppressionAdded"));
      setOpen(false);
      form.resetFields();
      await refresh();
    } catch (error) {
      message.error((error as Error).message);
    } finally {
      setSaving(false);
    }
  };

  const remove = async (id: string) => {
    try {
      await adminApi.removeMessagingSuppression(id);
      message.success(t("messaging.suppressionRemoved"));
      await refresh();
    } catch (error) {
      message.error((error as Error).message);
    }
  };

  return (
    <AdminPage
      title={t("messaging.suppressionsTitle")}
      subtitle={t("messaging.suppressionsSub", { total: rows.length })}
      extra={
        <Space wrap>
          {allowManage ? (
            <Button type="primary" icon={<PlusOutlined />} onClick={() => setOpen(true)}>
              {t("messaging.addSuppression")}
            </Button>
          ) : null}
          <Button
            icon={<ReloadOutlined />}
            loading={resource.isFetching}
            onClick={() => void refresh()}
          >
            {t("common.refresh")}
          </Button>
        </Space>
      }
    >
      <div className="fa-card fa-table-card">
        <Table<SuppressionRow>
          className="fa-protable"
          rowKey="id"
          loading={tableLoading(resource.isFetching, resource.isLoading && !hasRows)}
          dataSource={rows}
          pagination={false}
          locale={{
            emptyText:
              resource.isLoading && !hasRows ? (
                <ListSurfacePending />
              ) : resource.error ? (
                <AdminState
                  tone="error"
                  title={t("common.loadFailed")}
                  description={(resource.error as Error).message}
                  action={<Button onClick={() => void refresh()}>{t("common.retry")}</Button>}
                />
              ) : (
                <AdminState title={t("messaging.suppressionsEmpty")} />
              ),
          }}
          columns={[
            {
              title: t("messaging.channel"),
              dataIndex: "channel",
              width: 120,
              render: (ch: string) =>
                t(`messaging.channelValues.${ch}`, { defaultValue: ch }),
            },
            { title: t("messaging.address"), dataIndex: "address" },
            {
              title: t("messaging.reason"),
              dataIndex: "reason",
              render: (value?: string | null) => value || "—",
            },
            {
              title: t("common.operations"),
              key: "ops",
              width: 100,
              render: (_: unknown, row) =>
                allowManage ? (
                  <Popconfirm
                    title={`${t("common.delete")}?`}
                    okText={t("common.delete")}
                    okButtonProps={{ danger: true }}
                    onConfirm={() => void remove(row.id)}
                  >
                    <Button type="link" danger>
                      {t("common.delete")}
                    </Button>
                  </Popconfirm>
                ) : null,
            },
          ]}
        />
      </div>

      <Modal
        title={t("messaging.addSuppression")}
        width={DIALOG_WIDTHS.smallModal}
        open={open}
        onCancel={() => setOpen(false)}
        onOk={() => void add()}
        okText={t("messaging.addSuppression")}
        cancelText={t("common.cancel")}
        confirmLoading={saving}
        forceRender
      >
        <Form form={form} layout="vertical" initialValues={{ channel: "email" }} requiredMark="optional">
          <Form.Item name="channel" label={t("messaging.channel")} rules={[{ required: true }]}>
            <Select
              options={[
                { value: "email", label: t("messaging.channelValues.email") },
                { value: "sms", label: t("messaging.channelValues.sms") },
              ]}
            />
          </Form.Item>
          <Form.Item name="address" label={t("messaging.address")} rules={[{ required: true }]}>
            <Input placeholder="user@example.com / +1555…" />
          </Form.Item>
          <Form.Item name="reason" label={t("messaging.reason")}>
            <Input />
          </Form.Item>
        </Form>
      </Modal>
    </AdminPage>
  );
}
