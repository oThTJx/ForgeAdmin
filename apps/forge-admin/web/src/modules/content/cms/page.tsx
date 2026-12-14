import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import {
  Alert,
  App,
  Button,
  Card,
  DatePicker,
  Drawer,
  Form,
  Input,
  InputNumber,
  Popconfirm,
  Select,
  Space,
  Table,
  Tabs,
  Tag,
} from "antd";
import type { ColumnsType } from "antd/es/table";
import dayjs from "dayjs";
import type { Dayjs } from "dayjs";
import { useState } from "react";
import { useTranslation } from "react-i18next";
import { useIdentity } from "@/core/auth/identity";
import { formatDateTime } from "@/core/platform/format";
import { statusLabel, statusOptions } from "@/core/platform/status";
import { DIALOG_WIDTHS } from "@/core/platform/dialogs";
import { adminQueryKeys } from "@/core/query/keys";
import { cmsApi } from "@/runtime/forge-client";
import type { CmsContent, CmsContentInput } from "@/core/http/cms-api";
import { AdminPage } from "@/ui/AdminPage";

type ContentKind = "page" | "banner" | "announcement";

type ContentFormValue = {
  id?: string;
  kind: ContentKind;
  slug: string;
  title: string;
  body?: string;
  image_url?: string;
  link_url?: string;
  sort: number;
  status: string;
  window?: [Dayjs, Dayjs];
};

function can(permissions: readonly string[], code: string): boolean {
  return permissions.includes("*") || permissions.includes(code);
}

export default function CmsPage() {
  const { t } = useTranslation();
  const { message } = App.useApp();
  const queryClient = useQueryClient();
  const permissions = useIdentity().data?.permissions ?? [];
  const canWrite = can(permissions, "cms.manage");
  const [kind, setKind] = useState<ContentKind>("page");
  const [status, setStatus] = useState("");
  const [query, setQuery] = useState("");
  const [open, setOpen] = useState(false);
  const [form] = Form.useForm<ContentFormValue>();

  const listQuery = useQuery({
    queryKey: adminQueryKeys.cms.content({ kind, status, q: query }),
    queryFn: () => cmsApi.list({ kind, status, q: query, pageSize: 100 }),
  });
  const rows = listQuery.data?.data ?? [];

  const invalidate = () =>
    queryClient.invalidateQueries({ queryKey: adminQueryKeys.cms.all() });
  const save = useMutation({
    mutationFn: (body: CmsContentInput) => cmsApi.save(body),
    onSuccess: async () => {
      message.success(t("cms.saved"));
      setOpen(false);
      await invalidate();
    },
    onError: (error: unknown) => message.error(String(error)),
  });
  const setContentStatus = useMutation({
    mutationFn: ({ id, status }: { id: string; status: string }) =>
      cmsApi.setStatus(id, status),
    onSuccess: async () => {
      message.success(t("cms.saved"));
      await invalidate();
    },
    onError: (error: unknown) => message.error(String(error)),
  });
  const remove = useMutation({
    mutationFn: (id: string) => cmsApi.remove(id),
    onSuccess: async () => {
      message.success(t("cms.deleted"));
      await invalidate();
    },
    onError: (error: unknown) => message.error(String(error)),
  });

  const openCreate = () => {
    form.resetFields();
    form.setFieldsValue({
      kind,
      slug: "",
      title: "",
      body: "",
      sort: 0,
      status: "draft",
      window: undefined,
    });
    setOpen(true);
  };

  const submit = async () => {
    const values = await form.validateFields();
    save.mutate({
      id: values.id,
      kind: values.kind,
      slug: values.slug,
      title: values.title,
      body: values.body || null,
      image_url: values.image_url || null,
      link_url: values.link_url || null,
      sort: values.sort ?? 0,
      status: values.status,
      starts_at_unix_ms: values.window?.[0]?.valueOf() ?? 0,
      ends_at_unix_ms: values.window?.[1]?.valueOf() ?? 0,
    });
  };

  const columns: ColumnsType<CmsContent> = [
    { title: t("cms.titleField"), dataIndex: "title" },
    { title: t("cms.slug"), dataIndex: "slug" },
    {
      title: t("cms.status"),
      dataIndex: "status",
      render: (value: string) => (
        <Tag color={value === "published" ? "green" : value === "archived" ? "red" : "gold"}>
          {statusLabel(t, "cms", value)}
        </Tag>
      ),
    },
    { title: t("cms.sort"), dataIndex: "sort" },
    {
      title: t("cms.window"),
      key: "window",
      render: (_, row) =>
        row.starts_at_unix_ms === 0 && row.ends_at_unix_ms === 0
          ? t("cms.always")
          : `${formatDateTime(row.starts_at_unix_ms)} → ${formatDateTime(row.ends_at_unix_ms)}`,
    },
    {
      title: t("cms.updated"),
      dataIndex: "updated_at_unix_ms",
      render: (value: number) => formatDateTime(value),
    },
    {
      title: t("cms.actions"),
      key: "actions",
      render: (_, row) =>
        canWrite ? (
          <Space size={0} wrap>
            <Button
              type="link"
              onClick={() => {
                form.setFieldsValue({
                  id: row.id,
                  kind: row.kind,
                  slug: row.slug,
                  title: row.title,
                  body: row.body ?? "",
                  image_url: row.image_url ?? "",
                  link_url: row.link_url ?? "",
                  sort: row.sort,
                  status: row.status,
                  window:
                    row.starts_at_unix_ms || row.ends_at_unix_ms
                      ? [dayjs(row.starts_at_unix_ms), dayjs(row.ends_at_unix_ms)]
                      : undefined,
                });
                setOpen(true);
              }}
            >
              {t("cms.edit")}
            </Button>
            <Button
              type="link"
              onClick={() =>
                setContentStatus.mutate({
                  id: row.id,
                  status: row.status === "published" ? "draft" : "published",
                })
              }
            >
              {row.status === "published" ? t("cms.unpublish") : t("cms.publish")}
            </Button>
            <Popconfirm
              title={t("cms.confirmDelete")}
              okButtonProps={{ danger: true }}
              onConfirm={() => remove.mutate(row.id)}
            >
              <Button type="link" danger>
                {t("common.delete")}
              </Button>
            </Popconfirm>
          </Space>
        ) : null,
    },
  ];

  return (
    <AdminPage>
      <Card
        className="fa-card fa-table-card"
        title={t("cms.title")}
        extra={
          canWrite ? (
            <Button type="primary" onClick={openCreate}>
              {t("cms.create")}
            </Button>
          ) : null
        }
      >
        <Tabs
          activeKey={kind}
          onChange={(value) => {
            setKind(value as ContentKind);
            setStatus("");
          }}
          items={[
            { key: "page", label: t("cms.pages") },
            { key: "banner", label: t("cms.banners") },
            { key: "announcement", label: t("cms.announcements") },
          ]}
        />
        <Space wrap style={{ marginBottom: 16 }}>
          <Input.Search
            allowClear
            placeholder={t("cms.search")}
            style={{ width: 240 }}
            onSearch={setQuery}
          />
          <Select
            allowClear
            placeholder={t("cms.status")}
            style={{ width: 150 }}
            options={statusOptions(t, "cms", ["draft", "published", "archived"])}
            onChange={(value) => setStatus(value ?? "")}
          />
        </Space>
        {listQuery.isError ? (
          <Alert
            type="error"
            showIcon
            title={String(listQuery.error)}
            style={{ marginBottom: 16 }}
          />
        ) : null}
        <Table<CmsContent>
          rowKey="id"
          loading={listQuery.isLoading}
          dataSource={rows}
          columns={columns}
          pagination={{ pageSize: 20, showSizeChanger: false }}
        />
      </Card>

      <Drawer
        open={open}
        title={form.getFieldValue("id") ? t("cms.edit") : t("cms.create")}
        size={DIALOG_WIDTHS.formDrawerWide}
        onClose={() => setOpen(false)}
        extra={
          <Space>
            <Button onClick={() => setOpen(false)}>{t("common.cancel")}</Button>
            <Button type="primary" loading={save.isPending} onClick={() => void submit()}>
              {t("common.save")}
            </Button>
          </Space>
        }
        forceRender
      >
        <Form<ContentFormValue> form={form} layout="vertical">
          <Form.Item name="id" hidden>
            <Input />
          </Form.Item>
          <div className="fa-form-grid">
            <Form.Item name="kind" label={t("cms.kind")} rules={[{ required: true }]}>
              <Select
                options={[
                  { value: "page", label: t("cms.pages") },
                  { value: "banner", label: t("cms.banners") },
                  { value: "announcement", label: t("cms.announcements") },
                ]}
              />
            </Form.Item>
            <Form.Item name="slug" label={t("cms.slug")} rules={[{ required: true }]}>
              <Input placeholder="about-us" />
            </Form.Item>
            <Form.Item name="status" label={t("cms.status")}>
              <Select
                options={statusOptions(t, "cms", ["draft", "published", "archived"])}
              />
            </Form.Item>
            <Form.Item name="sort" label={t("cms.sort")}>
              <InputNumber style={{ width: "100%" }} />
            </Form.Item>
          </div>
          <Form.Item name="title" label={t("cms.titleField")} rules={[{ required: true }]}>
            <Input />
          </Form.Item>
          <Form.Item name="body" label={t("cms.body")}>
            <Input.TextArea rows={8} />
          </Form.Item>
          <div className="fa-form-grid">
            <Form.Item name="image_url" label={t("cms.imageUrl")}>
              <Input />
            </Form.Item>
            <Form.Item name="link_url" label={t("cms.linkUrl")}>
              <Input />
            </Form.Item>
          </div>
          <Form.Item name="window" label={t("cms.window")} extra={t("cms.alwaysHint")}>
            <DatePicker.RangePicker showTime style={{ width: "100%" }} />
          </Form.Item>
        </Form>
      </Drawer>
    </AdminPage>
  );
}
