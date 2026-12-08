import { PlusOutlined, ReloadOutlined } from "@ant-design/icons";
import { DIALOG_WIDTHS, newIdempotencyKey } from "@/admin";
import { adminQueryKeys } from "@/admin/query/keys";
import { queryPolicy } from "@/admin/query/policies";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import {
  App,
  Button,
  Form,
  Input,
  Modal,
  Popconfirm,
  Select,
  Space,
  Table,
  Tag,
} from "antd";
import { useCallback, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { AdminPage } from "../../../components/AdminPage";
import { AdminState } from "../../../components/AdminState";
import { adminApi } from "../../../forge-client";
import { ListSurfacePending } from "../../../shell/list-surface";
import { tableLoading } from "../../../shell/table-loading";
import { useAsyncResource } from "../../../shell/use-async-resource";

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

type SuppressionRow = {
  id: string;
  channel: string;
  address: string;
  reason?: string | null;
};

function buildAudience(values: CampaignForm) {
  const ids = (values.userIds ?? "")
    .split(/[\s,]+/)
    .map((value) => value.trim())
    .filter(Boolean);
  return values.audienceKind === "users"
    ? { kind: "users" as const, ids }
    : { kind: "all" as const };
}

export function MessagingCampaignsPage() {
  const { t } = useTranslation();
  const { message, modal } = App.useApp();
  const queryClient = useQueryClient();
  const [open, setOpen] = useState(false);
  const [submitting, setSubmitting] = useState(false);
  const [previewText, setPreviewText] = useState<string | null>(null);
  const [draftId, setDraftId] = useState<string | null>(null);
  const [suppressOpen, setSuppressOpen] = useState(false);
  const [suppressSaving, setSuppressSaving] = useState(false);
  const [page, setPage] = useState(1);
  const [pageSize, setPageSize] = useState(20);
  const [form] = Form.useForm<CampaignForm>();
  const [suppressForm] = Form.useForm<{ channel: string; address: string; reason?: string }>();
  const idempotencyKeyRef = useRef(newIdempotencyKey());

  const resource = useAsyncResource(
    ["messaging", "campaigns", page, pageSize],
    useCallback(
      () =>
        adminApi.messagingCampaigns({
          start: (page - 1) * pageSize,
          limit: pageSize,
        }),
      [page, pageSize],
    ),
    { data: [] as CampaignRow[], total: 0 },
    { onError: (text) => message.error(text) },
  );
  const rows = resource.data.data ?? [];
  const total = resource.data.total ?? 0;
  const hasRows = rows.length > 0;
  const channelsQuery = useQuery({
    queryKey: adminQueryKeys.messaging.channels(),
    queryFn: adminApi.messagingChannels,
    ...queryPolicy.reference,
  });
  const suppressionsQuery = useQuery({
    queryKey: adminQueryKeys.messaging.suppressions(),
    queryFn: () => adminApi.messagingSuppressions({ start: 0, limit: 50 }),
    ...queryPolicy.reference,
  });
  const smsEnabled = channelsQuery.data?.data?.sms !== false;
  const smsDisabledReason =
    channelsQuery.data?.data?.sms_disabled_reason ?? null;
  const suppressions = (suppressionsQuery.data?.data ?? []) as SuppressionRow[];
  const refreshSuppressions = useCallback(async () => {
    await queryClient.invalidateQueries({
      queryKey: adminQueryKeys.messaging.suppressions(),
    });
  }, [queryClient]);

  const addSuppression = async () => {
    const values = await suppressForm.validateFields();
    setSuppressSaving(true);
    try {
      await adminApi.addMessagingSuppression({
        channel: values.channel,
        address: values.address,
        reason: values.reason || undefined,
      });
      message.success(t("messaging.suppressionAdded"));
      setSuppressOpen(false);
      suppressForm.resetFields();
      await refreshSuppressions();
    } catch (error) {
      message.error((error as Error).message);
    } finally {
      setSuppressSaving(false);
    }
  };

  const removeSuppression = async (id: string) => {
    try {
      await adminApi.removeMessagingSuppression(id);
      message.success(t("messaging.suppressionRemoved"));
      await refreshSuppressions();
    } catch (error) {
      message.error((error as Error).message);
    }
  };

  const openComposer = () => {
    form.setFieldsValue({
      level: "info",
      audienceKind: "all",
      channels: ["in_app"],
    });
    idempotencyKeyRef.current = newIdempotencyKey();
    setDraftId(null);
    setPreviewText(null);
    setOpen(true);
  };

  const preview = async () => {
    const values = await form.validateFields();
    const audience = buildAudience(values);
    try {
      const res = await adminApi.previewMessagingCampaign({
        title: values.title,
        body: values.body,
        level: values.level || "info",
        link: values.link || undefined,
        audience,
        channels: values.channels?.length ? values.channels : ["in_app"],
        draft_id: draftId ?? undefined,
      });
      const sample = (res.data?.sample ?? []).join(", ") || "—";
      setPreviewText(
        t("messaging.previewResult", {
          count: res.data?.count ?? 0,
          sample,
        }),
      );
    } catch (error) {
      message.error((error as Error).message);
    }
  };

  const saveDraft = async () => {
    const values = await form.validateFields();
    const audience = buildAudience(values);
    setSubmitting(true);
    try {
      const res = await adminApi.saveMessagingCampaignDraft({
        title: values.title,
        body: values.body,
        level: values.level || "info",
        link: values.link || undefined,
        audience,
        channels: values.channels?.length ? values.channels : ["in_app"],
      });
      setDraftId(res.data?.id ?? null);
      message.success(t("messaging.draftSaved"));
      await resource.reload();
    } catch (error) {
      message.error((error as Error).message);
    } finally {
      setSubmitting(false);
    }
  };

  const send = async () => {
    const values = await form.validateFields();
    const audience = buildAudience(values);
    const ids = audience.kind === "users" ? (audience.ids ?? []) : [];
    const audienceLabel =
      audience.kind === "all"
        ? t("messaging.audienceAll")
        : t("messaging.audienceUsersCount", { count: ids.length });

    modal.confirm({
      title: t("messaging.confirmTitle"),
      content: (
        <div className="fa-campaign-confirm">
          <p>{t("messaging.confirmBody", { audience: audienceLabel })}</p>
          {previewText ? <p className="fa-muted">{previewText}</p> : null}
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
              draft_id: draftId ?? undefined,
            },
            idempotencyKeyRef.current,
          );
          message.success(t("messaging.sent"));
          setOpen(false);
          form.resetFields();
          setDraftId(null);
          setPreviewText(null);
          await resource.reload();
        } catch (error) {
          message.error((error as Error).message);
          throw error;
        } finally {
          setSubmitting(false);
        }
      },
    });
  };

  const cancelCampaign = (row: CampaignRow) => {
    modal.confirm({
      title: t("messaging.cancelCampaign"),
      content: row.title,
      okText: t("messaging.cancelCampaign"),
      cancelText: t("common.cancel"),
      okButtonProps: { danger: true },
      onOk: async () => {
        try {
          await adminApi.cancelMessagingCampaign(row.id);
          message.success(t("messaging.cancelled"));
          await resource.reload();
        } catch (error) {
          message.error((error as Error).message);
          throw error;
        }
      },
    });
  };

  return (
    <AdminPage
      title={t("messaging.campaignsTitle")}
      subtitle={
        resource.initialLoading ? (
          <span className="fa-sk-subtitle" aria-hidden />
        ) : (
          t("messaging.campaignsSub", { total })
        )
      }
      extra={
        <Space wrap>
          <Button
            type="primary"
            icon={<PlusOutlined />}
            onClick={openComposer}
          >
            {t("messaging.compose")}
          </Button>
          <Button icon={<ReloadOutlined />} loading={resource.loading} onClick={() => void resource.reload()}>
            {t("common.refresh")}
          </Button>
        </Space>
      }
    >
      <div className="fa-card fa-table-card">
        <Table<CampaignRow>
          className="fa-protable"
          rowKey="id"
          loading={tableLoading(
            resource.loading,
            resource.initialLoading && !hasRows,
          )}
          dataSource={rows}
          scroll={{ x: "max-content" }}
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
            emptyText:
              resource.initialLoading && !hasRows ? (
                <ListSurfacePending />
              ) : resource.error ? (
                <AdminState
                  tone="error"
                  title={t("common.loadFailed")}
                  description={resource.error}
                  action={<Button onClick={() => void resource.reload()}>{t("common.retry")}</Button>}
                />
              ) : (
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
            {
              title: t("common.operations"),
              key: "actions",
              width: 100,
              render: (_: unknown, row: CampaignRow) =>
                ["draft", "queued", "sending"].includes(row.status) ? (
                  <Button type="link" danger onClick={() => cancelCampaign(row)}>
                    {t("messaging.cancelCampaign")}
                  </Button>
                ) : null,
            },
          ]}
        />
      </div>

      <div className="fa-card fa-table-card" style={{ marginTop: 16 }}>
        <Space style={{ marginBottom: 12 }} wrap>
          <strong>{t("messaging.suppressionsTitle")}</strong>
          <Button size="small" onClick={() => setSuppressOpen(true)}>
            {t("messaging.addSuppression")}
          </Button>
        </Space>
        <Table<SuppressionRow>
          className="fa-protable"
          rowKey="id"
          size="small"
          pagination={false}
          dataSource={suppressions}
          locale={{
            emptyText: t("messaging.suppressionsEmpty"),
          }}
          columns={[
            {
              title: t("messaging.channel"),
              dataIndex: "channel",
              width: 100,
              render: (ch: string) =>
                t(`messaging.channelValues.${ch}`, { defaultValue: ch }),
            },
            { title: t("messaging.address"), dataIndex: "address" },
            {
              title: t("messaging.reason"),
              dataIndex: "reason",
              render: (v?: string | null) => v || "—",
            },
            {
              title: t("common.operations"),
              key: "ops",
              width: 100,
              render: (_: unknown, row) => (
                <Popconfirm
                  title={`${t("common.delete")}?`}
                  okText={t("common.delete")}
                  okButtonProps={{ danger: true }}
                  onConfirm={() => removeSuppression(row.id)}
                >
                  <Button type="link" danger>
                    {t("common.delete")}
                  </Button>
                </Popconfirm>
              ),
            },
          ]}
        />
      </div>

      <Modal
        title={t("messaging.addSuppression")}
        width={DIALOG_WIDTHS.smallModal}
        open={suppressOpen}
        onCancel={() => setSuppressOpen(false)}
        onOk={() => void addSuppression()}
        okText={t("messaging.addSuppression")}
        cancelText={t("common.cancel")}
        confirmLoading={suppressSaving}
        forceRender
      >
        <Form form={suppressForm} layout="vertical" initialValues={{ channel: "email" }}>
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

      <Modal
        title={t("messaging.compose")}
        width={DIALOG_WIDTHS.formModal}
        open={open}
        onCancel={() => setOpen(false)}
        footer={
          <Space wrap>
            <Button onClick={() => setOpen(false)}>{t("common.cancel")}</Button>
            <Button onClick={() => void preview()}>{t("messaging.preview")}</Button>
            <Button loading={submitting} onClick={() => void saveDraft()}>
              {t("messaging.saveDraft")}
            </Button>
            <Button type="primary" loading={submitting} onClick={() => void send()}>
              {t("messaging.send")}
            </Button>
          </Space>
        }
        forceRender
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
                ...(smsEnabled
                  ? [{ value: "sms", label: t("messaging.channelValues.sms") }]
                  : []),
              ]}
            />
          </Form.Item>
          {!smsEnabled && smsDisabledReason ? (
            <p className="fa-muted">{t("messaging.smsDisabled", { reason: smsDisabledReason })}</p>
          ) : null}
          {previewText ? <p className="fa-muted">{previewText}</p> : null}
        </Form>
      </Modal>
    </AdminPage>
  );
}
