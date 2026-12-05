import { PlusOutlined, ReloadOutlined } from "@ant-design/icons";
import { PageContainer } from "@ant-design/pro-components";
import {
  App,
  Button,
  Card,
  Form,
  Input,
  Modal,
  Select,
  Space,
  Table,
  Tag,
} from "antd";
import { useCallback, useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { adminApi } from "../../../forge-client";

type CampaignRow = {
  id: string;
  title: string;
  body: string;
  level: string;
  status: string;
  audience_kind: string;
  created_at_unix: number;
  sent_at_unix?: number | null;
};

type CampaignForm = {
  title: string;
  body: string;
  level?: string;
  link?: string;
  audienceKind: "all" | "users";
  userIds?: string;
  channels: string[];
};

export function MessagingCampaignsPage() {
  const { t } = useTranslation();
  const { message } = App.useApp();
  const [rows, setRows] = useState<CampaignRow[]>([]);
  const [total, setTotal] = useState(0);
  const [loading, setLoading] = useState(false);
  const [open, setOpen] = useState(false);
  const [form] = Form.useForm<CampaignForm>();

  const load = useCallback(async () => {
    setLoading(true);
    try {
      const body = await adminApi.messagingCampaigns({ start: 0, limit: 100 });
      setRows(body.data ?? []);
      setTotal(body.total ?? 0);
    } catch (error) {
      message.error((error as Error).message);
    } finally {
      setLoading(false);
    }
  }, [message]);

  useEffect(() => {
    void load();
  }, [load]);

  const send = async () => {
    const values = await form.validateFields();
    const audience =
      values.audienceKind === "users"
        ? {
            kind: "users" as const,
            ids: (values.userIds ?? "")
              .split(/[\s,]+/)
              .map((s) => s.trim())
              .filter(Boolean),
          }
        : { kind: "all" as const };
    try {
      await adminApi.sendMessagingCampaign({
        title: values.title,
        body: values.body,
        level: values.level || "info",
        link: values.link || undefined,
        audience,
        channels: values.channels?.length ? values.channels : ["in_app"],
      });
      message.success(t("messaging.sent"));
      setOpen(false);
      form.resetFields();
      void load();
    } catch (error) {
      message.error((error as Error).message);
    }
  };

  return (
    <PageContainer
      header={{
        title: t("messaging.campaignsTitle"),
        subTitle: t("messaging.campaignsSub", { total }),
        extra: [
          <Button
            key="new"
            type="primary"
            icon={<PlusOutlined />}
            onClick={() => {
              form.setFieldsValue({
                level: "info",
                audienceKind: "all",
                channels: ["in_app"],
              });
              setOpen(true);
            }}
          >
            {t("messaging.compose")}
          </Button>,
          <Button key="refresh" icon={<ReloadOutlined />} loading={loading} onClick={() => void load()}>
            {t("common.refresh")}
          </Button>,
        ],
      }}
    >
      <Card variant="borderless" className="fa-card">
        <Table<CampaignRow>
          rowKey="id"
          loading={loading}
          dataSource={rows}
          pagination={false}
          columns={[
            { title: t("messaging.title"), dataIndex: "title" },
            {
              title: t("messaging.status"),
              dataIndex: "status",
              width: 120,
              render: (status: string) => <Tag>{status}</Tag>,
            },
            {
              title: t("messaging.audience"),
              dataIndex: "audience_kind",
              width: 120,
            },
            {
              title: t("messaging.level"),
              dataIndex: "level",
              width: 100,
            },
          ]}
        />
      </Card>

      <Modal
        title={t("messaging.compose")}
        open={open}
        onCancel={() => setOpen(false)}
        onOk={() => void send()}
        okText={t("messaging.send")}
        destroyOnHidden
      >
        <Form<CampaignForm> form={form} layout="vertical">
          <Form.Item
            name="title"
            label={t("messaging.title")}
            rules={[{ required: true }]}
          >
            <Input />
          </Form.Item>
          <Form.Item
            name="body"
            label={t("messaging.body")}
            rules={[{ required: true }]}
          >
            <Input.TextArea rows={4} />
          </Form.Item>
          <Form.Item name="level" label={t("messaging.level")}>
            <Select
              options={[
                { value: "info", label: "info" },
                { value: "success", label: "success" },
                { value: "warning", label: "warning" },
              ]}
            />
          </Form.Item>
          <Form.Item name="link" label={t("messaging.link")}>
            <Input placeholder="/profile" />
          </Form.Item>
          <Form.Item
            name="audienceKind"
            label={t("messaging.audience")}
            rules={[{ required: true }]}
          >
            <Select
              options={[
                { value: "all", label: t("messaging.audienceAll") },
                { value: "users", label: t("messaging.audienceUsers") },
              ]}
            />
          </Form.Item>
          <Form.Item noStyle shouldUpdate={(prev, next) => prev.audienceKind !== next.audienceKind}>
            {({ getFieldValue }) =>
              getFieldValue("audienceKind") === "users" ? (
                <Form.Item
                  name="userIds"
                  label={t("messaging.userIds")}
                  rules={[{ required: true }]}
                >
                  <Input.TextArea rows={2} placeholder="admin, user-1" />
                </Form.Item>
              ) : null
            }
          </Form.Item>
          <Form.Item name="channels" label={t("messaging.channels")}>
            <Select
              mode="multiple"
              options={[
                { value: "in_app", label: "in_app" },
                { value: "email", label: "email (log)" },
                { value: "sms", label: "sms (log)" },
              ]}
            />
          </Form.Item>
          <Space />
        </Form>
      </Modal>
    </PageContainer>
  );
}
