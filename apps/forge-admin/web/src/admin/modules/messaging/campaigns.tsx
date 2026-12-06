import { PlusOutlined, ReloadOutlined } from "@ant-design/icons";
import { newIdempotencyKey } from "@/admin";
import {
  App,
  Button,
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
import { AdminPage } from "../../../components/AdminPage";
import { AdminState } from "../../../components/AdminState";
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
  const { message, modal } = App.useApp();
  const [rows, setRows] = useState<CampaignRow[]>([]);
  const [total, setTotal] = useState(0);
  const [loading, setLoading] = useState(false);
  const [open, setOpen] = useState(false);
  const [submitting, setSubmitting] = useState(false);
  const [page, setPage] = useState(1);
  const [pageSize, setPageSize] = useState(20);
  const [form] = Form.useForm<CampaignForm>();

  const load = useCallback(async () => {
    setLoading(true);
    try {
      const body = await adminApi.messagingCampaigns({
        start: (page - 1) * pageSize,
        limit: pageSize,
      });
      setRows(body.data ?? []);
      setTotal(body.total ?? 0);
    } catch (error) {
      message.error((error as Error).message);
    } finally {
      setLoading(false);
    }
  }, [message, page, pageSize]);

  useEffect(() => {
    void load();
  }, [load]);

  const openComposer = () => {
    form.setFieldsValue({
      level: "info",
      audienceKind: "all",
      channels: ["in_app"],
    });
    setOpen(true);
  };

  const send = async () => {
    const values = await form.validateFields();
    const ids = (values.userIds ?? "")
      .split(/[\s,]+/)
      .map((value) => value.trim())
      .filter(Boolean);
    const audience =
      values.audienceKind === "users"
        ? { kind: "users" as const, ids }
        : { kind: "all" as const };
    const audienceLabel =
      audience.kind === "all"
        ? t("messaging.audienceAll")
        : t("messaging.audienceUsersCount", { count: ids.length });

    modal.confirm({
      title: t("messaging.confirmTitle"),
      content: (
        <div className="fa-campaign-confirm">
          <p>{t("messaging.confirmBody", { audience: audienceLabel })}</p>
          <strong>{values.title}</strong>
          <p className="fa-muted">{values.body}</p>
        </div>
      ),
      okText: t("messaging.confirmSend"),
      cancelText: t("common.cancel"),
      okButtonProps: { danger: audience.kind === "all" },
      onOk: async () => {
        setSubmitting(true);
        try {
          await adminApi.sendMessagingCampaign(
            {
              title: values.title,
              body: values.body,
              level: values.level || "info",
              link: values.link || undefined,
              audience,
              channels: values.channels?.length ? values.channels : ["in_app"],
            },
            newIdempotencyKey(),
          );
          message.success(t("messaging.sent"));
          setOpen(false);
          form.resetFields();
          await load();
        } catch (error) {
          message.error((error as Error).message);
          throw error;
        } finally {
          setSubmitting(false);
        }
      },
    });
  };

  return (
    <AdminPage
      title={t("messaging.campaignsTitle")}
      subtitle={t("messaging.campaignsSub", { total })}
      extra={
        <Space wrap>
          <Button
            type="primary"
            icon={<PlusOutlined />}
            onClick={openComposer}
          >
            {t("messaging.compose")}
          </Button>
          <Button icon={<ReloadOutlined />} loading={loading} onClick={() => void load()}>
            {t("common.refresh")}
          </Button>
        </Space>
      }
    >
      <div className="fa-card fa-table-card">
        <Table<CampaignRow>
          className="fa-protable"
          rowKey="id"
          loading={loading}
          dataSource={rows}
          pagination={{
            current: page,
            pageSize,
            total,
            showSizeChanger: true,
            onChange: (nextPage, nextPageSize) => {
              setPage(nextPageSize !== pageSize ? 1 : nextPage);
              setPageSize(nextPageSize);
            },
            showTotal: (count) => t("common.total", { total: count }),
          }}
          locale={{
            emptyText: (
              <AdminState
                title={t("messaging.campaignsEmptyTitle")}
                description={t("messaging.campaignsEmptyBody")}
              />
            ),
          }}
          columns={[
            { title: t("messaging.title"), dataIndex: "title" },
            {
              title: t("messaging.status"),
              dataIndex: "status",
              width: 120,
              render: (status: string) => (
                <Tag>{t(`messaging.statusValues.${status}`, { defaultValue: status })}</Tag>
              ),
            },
            {
              title: t("messaging.audience"),
              dataIndex: "audience_kind",
              width: 120,
              render: (audience: string) =>
                audience === "all"
                  ? t("messaging.audienceAll")
                  : t("messaging.audienceUsers"),
            },
            {
              title: t("messaging.level"),
              dataIndex: "level",
              width: 100,
              render: (level: string) => (
                <Tag>{t(`messaging.levelValues.${level}`, { defaultValue: level })}</Tag>
              ),
            },
          ]}
        />
      </div>

      <Modal
        title={t("messaging.compose")}
        open={open}
        onCancel={() => setOpen(false)}
        onOk={() => void send()}
        okText={t("messaging.send")}
        confirmLoading={submitting}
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
                { value: "info", label: t("messaging.levelValues.info") },
                { value: "success", label: t("messaging.levelValues.success") },
                { value: "warning", label: t("messaging.levelValues.warning") },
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
                { value: "in_app", label: t("messaging.channelValues.in_app") },
                { value: "email", label: t("messaging.channelValues.email") },
                { value: "sms", label: t("messaging.channelValues.sms") },
              ]}
            />
          </Form.Item>
          <Space />
        </Form>
      </Modal>
    </AdminPage>
  );
}
