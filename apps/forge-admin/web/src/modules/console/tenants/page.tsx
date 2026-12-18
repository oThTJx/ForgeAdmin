import {
  ApartmentOutlined,
  DeleteOutlined,
  EditOutlined,
  PlusOutlined,
} from "@ant-design/icons";
import { useTenantUiPolicy } from "@/core/auth/tenant-mode";
import { DIALOG_WIDTHS } from "@/core/platform/dialogs";
import { defaultProTableOptions } from "@/core/platform/table-ux";
import { adminQueryKeys } from "@/core/query/keys";
import { useProTableCache } from "@/core/query/pro-table";
import { useListViews } from "@/runtime/list-views";
import { AdminState } from "@/ui/AdminState";
import { ListViewBar } from "@/ui/list-views-bar";
import { adminApi, client } from "@/runtime/forge-client";
import {
  ProTable,
  type ActionType,
  type ProColumns,
  type ProFormInstance,
} from "@ant-design/pro-components";
import { resolveUploadTarget } from "@/modules/infra/integrations/model";
import {
  App,
  Button,
  Form,
  Input,
  Modal,
  Popconfirm,
  Select,
  Space,
  Tag,
  Tooltip,
  Typography,
  Upload,
} from "antd";
import dayjs from "dayjs";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useTranslation } from "react-i18next";
import { buildTenantPayload } from "./payload";

type TenantRow = {
  id: string;
  name: string;
  status: "active" | "disabled" | "suspended" | "pending_deletion";
  description?: string | null;
  product_ids?: string[];
  /** Members holding the tenant system role of any assigned product. */
  admin_user_ids: string[];
  /** `admin_user_ids` resolved through the users directory, same order. */
  admin_usernames: string[];
  created_at: number;
  updated_at: number;
  user_count: number;
  dept_count: number;
};

type TenantForm = {
  name: string;
  status: "active" | "disabled";
  description?: string;
  product_ids?: string[];
  admin_user_ids?: string[];
  owner_email?: string;
  owner_name?: string;
  initial_password?: string;
  attachment_file_ids?: string[];
};

type ProductRow = {
  id: string;
  title: string;
  title_i18n?: Record<string, string>;
  apps: string[];
};

type TenantListInput = {
  page: number;
  pageSize: number;
  q?: string;
};

type TenantTableParams = {
  current?: number;
  pageSize?: number;
  q?: string;
};

const DEFAULT_TENANT = "default";
/** Administrator tags a list cell shows before it collapses the rest. */
const ADMIN_TAG_LIMIT = 3;
/** Remote administrator search settles this long after the last keystroke. */
const ADMIN_SEARCH_DEBOUNCE_MS = 300;

function formatUnix(seconds: number): string {
  if (!seconds) return "—";
  return dayjs.unix(seconds).format("YYYY-MM-DD HH:mm");
}

function renderAdminTags(names: string[]) {
  if (!names.length) return "-";
  const shown = names.slice(0, ADMIN_TAG_LIMIT);
  const hidden = names.slice(ADMIN_TAG_LIMIT);
  return (
    <Space size={4} wrap>
      {shown.map((name) => (
        <Tag key={name}>{name}</Tag>
      ))}
      {hidden.length > 0 && (
        <Tooltip title={hidden.join(", ")}>
          <Tag>+{hidden.length}</Tag>
        </Tooltip>
      )}
    </Space>
  );
}

export default function TenantsPage() {
  const { t, i18n } = useTranslation();
  const { message } = App.useApp();
  const policy = useTenantUiPolicy();
  const queryClient = useQueryClient();
  const actionRef = useRef<ActionType>(null);
  const searchFormRef = useRef<ProFormInstance | undefined>(undefined);
  const [form] = Form.useForm<TenantForm>();
  const [open, setOpen] = useState(false);
  const [editing, setEditing] = useState<TenantRow | null>(null);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [uploadingAttachment, setUploadingAttachment] = useState(false);
  const attachmentIds =
    (Form.useWatch("attachment_file_ids", form) as string[] | undefined) ?? [];
  const [adminSearch, setAdminSearch] = useState("");
  const [adminQuery, setAdminQuery] = useState("");
  const selectedAdminIds = Form.useWatch("admin_user_ids", form) as
    | string[]
    | undefined;

  useEffect(() => {
    const timer = window.setTimeout(
      () => setAdminQuery(adminSearch.trim()),
      ADMIN_SEARCH_DEBOUNCE_MS,
    );
    return () => window.clearTimeout(timer);
  }, [adminSearch]);

  const { data: products = [] } = useQuery({
    queryKey: ["admin", "product-catalog"],
    queryFn: async () => {
      const body = await client.get<{ data: ProductRow[] }>(
        "/admin/product-catalog",
      );
      return body.data ?? [];
    },
    enabled: policy.mode === "multi",
  });

  // Administrator options come from the users directory — the same listing the
  // user console reads — through its remote search, so an administrator beyond
  // the first page is still pickable. A tenant is created with an administrator
  // in both scope modes, so the picker is never mode-gated.
  const {
    data: adminUsers = [],
    isFetching: adminUsersLoading,
    error: adminUsersError,
  } = useQuery({
    queryKey: adminQueryKeys.tenants.adminOptions(adminQuery),
    queryFn: async () => {
      const body = await adminApi.systemUsers(adminQuery);
      // The server refuses a platform operator as a tenant administrator, so the
      // picker never offers one.
      return (body.data ?? []).filter((user) => !user.is_super_admin);
    },
    enabled: open,
  });
  const adminUsersErrorMessage = adminUsersError
    ? (adminUsersError as Error).message
    : null;

  // Every selected administrator keeps a label while the remote page narrows:
  // the edited row's own names seed the prefill, the fetched page supplies the
  // rest, and an id seen in neither still renders as itself rather than blank.
  const adminOptions = useMemo(() => {
    const labels = new Map<string, string>();
    editing?.admin_user_ids.forEach((id, index) => {
      labels.set(id, editing.admin_usernames[index]);
    });
    for (const user of adminUsers) labels.set(user.id, user.username);
    for (const id of selectedAdminIds ?? []) {
      if (!labels.has(id)) labels.set(id, id);
    }
    return [...labels.entries()].map(([value, label]) => ({ value, label }));
  }, [adminUsers, editing, selectedAdminIds]);

  const selectTenantInput = useCallback((params: TenantTableParams): TenantListInput => {
    return {
      page: Number(params.current ?? 1),
      pageSize: Number(params.pageSize ?? 20),
      q: params.q ? String(params.q) : undefined,
    };
  }, []);
  const loadTenantPage = useCallback(async (input: TenantListInput) => {
    const qs = new URLSearchParams();
    qs.set("pagination[page]", String(input.page));
    qs.set("pagination[pageSize]", String(input.pageSize));
    if (input.q?.trim()) qs.set("q", input.q.trim());
    const body = await client.get<{ data: TenantRow[]; total: number }>(
      `/admin/tenants?${qs.toString()}`,
    );
    return { data: body.data ?? [], total: body.total ?? 0 };
  }, []);
  const { request: requestTenantPage, clearForReload: clearTenantPages } =
    useProTableCache<TenantTableParams, TenantListInput, TenantRow>({
      keyPrefix: adminQueryKeys.tenants.pages(),
      selectInput: selectTenantInput,
      load: loadTenantPage,
    });

  const reload = useCallback(async () => {
    clearTenantPages();
    await actionRef.current?.reload();
  }, [clearTenantPages]);

  const saveMutation = useMutation({
    mutationFn: async (values: TenantForm) => {
      const body = buildTenantPayload(
        values,
        policy.mode,
        editing
          ? { kind: "edit", currentAdminIds: editing.admin_user_ids }
          : { kind: "create" },
      );
      if (editing) {
        await client.put(`/admin/tenants/${encodeURIComponent(editing.id)}`, body);
      } else {
        await client.post("/admin/tenants", body);
      }
    },
    onSuccess: async () => {
      message.success(t("common.saved"));
      setOpen(false);
      setEditing(null);
      form.resetFields();
      await queryClient.invalidateQueries({ queryKey: adminQueryKeys.tenants.all() });
      await reload();
    },
    onError: (err: Error) => message.error(err.message),
  });

  const deleteMutation = useMutation({
    mutationFn: (id: string) =>
      client.del(`/admin/tenants/${encodeURIComponent(id)}`),
    onSuccess: async () => {
      message.success(t("common.deleted"));
      await queryClient.invalidateQueries({ queryKey: adminQueryKeys.tenants.all() });
      await reload();
    },
    onError: (err: Error) => message.error(err.message),
  });

  const lifecycleMutation = useMutation({
    mutationFn: async ({
      id,
      action,
    }: {
      id: string;
      action: "suspend" | "resume" | "request-delete" | "cancel-delete";
    }) =>
      client.post(
        `/admin/tenants/${encodeURIComponent(id)}/${action}`,
      ),
    onSuccess: async () => {
      message.success(t("common.saved"));
      await queryClient.invalidateQueries({ queryKey: adminQueryKeys.tenants.all() });
      await reload();
    },
    onError: (err: Error) => message.error(err.message),
  });

  const exportMutation = useMutation({
    mutationFn: (id: string) =>
      client.post<{ data: unknown }>(
        `/admin/tenants/${encodeURIComponent(id)}/export`,
      ),
    onSuccess: (body, id) => {
      const blob = new Blob([JSON.stringify(body.data ?? body, null, 2)], {
        type: "application/json",
      });
      const url = URL.createObjectURL(blob);
      const link = document.createElement("a");
      link.href = url;
      link.download = `tenant-${id}-archive.json`;
      link.click();
      URL.revokeObjectURL(url);
      message.success(t("common.saved"));
    },
    onError: (err: Error) => message.error(err.message),
  });

  const openCreate = () => {
    setEditing(null);
    setAdminSearch("");
    setAdminQuery("");
    form.resetFields();
    form.setFieldsValue({
      name: "",
      status: "active",
      description: "",
      product_ids: [],
      admin_user_ids: [],
      owner_email: "",
      owner_name: "",
      initial_password: "",
      attachment_file_ids: [],
    });
    setOpen(true);
  };

  const openEdit = (row: TenantRow) => {
    setEditing(row);
    setAdminSearch("");
    setAdminQuery("");
    form.setFieldsValue({
      name: row.name,
      // Lifecycle states are changed through the dedicated actions, not the
      // edit form, which only toggles active/disabled.
      status: row.status === "active" ? "active" : "disabled",
      description: row.description ?? "",
      product_ids: row.product_ids ?? [],
      admin_user_ids: row.admin_user_ids,
    });
    setOpen(true);
  };

  const uploadAttachment = async (file: File) => {
    setUploadingAttachment(true);
    try {
      const intent = await adminApi.createUploadUrl({
        filename: file.name,
        content_type: file.type || "application/octet-stream",
        expected_size: file.size,
      });
      const target = resolveUploadTarget(client.baseUrl, intent);
      const headers: Record<string, string> = { ...target.headers };
      if (!Object.keys(headers).some((key) => key.toLowerCase() === "content-type")) {
        headers["content-type"] = file.type || "application/octet-stream";
      }
      const response = await fetch(target.url, {
        method: target.method,
        headers,
        body: file,
      });
      if (!response.ok) throw new Error(`upload failed (${response.status})`);
      const done = await adminApi.completeUpload(intent.intent_id);
      const fileId = String((done.data as { id?: string } | undefined)?.id ?? intent.intent_id);
      form.setFieldValue("attachment_file_ids", [...attachmentIds, fileId]);
      message.success(t("common.uploaded"));
    } catch (err) {
      message.error((err as Error).message);
    } finally {
      setUploadingAttachment(false);
    }
    return false;
  };

  const columnsDef = useMemo<ProColumns<TenantRow>[]>(() => {
    return [
      { title: t("common.search"), dataIndex: "q", hideInTable: true },
      {
        title: t("tenants.name"),
        dataIndex: "name",
        search: false,
        render: (_, row) => (
          <Space size={6}>
            <ApartmentOutlined aria-hidden />
            <span>{row.name}</span>
          </Space>
        ),
      },
      {
        title: t("tenants.status"),
        dataIndex: "status",
        search: false,
        width: 110,
        render: (_, row) => {
          const color =
            row.status === "active"
              ? "success"
              : row.status === "suspended"
                ? "warning"
                : row.status === "pending_deletion"
                  ? "error"
                  : "default";
          const label =
            row.status === "active"
              ? t("tenants.statusActive")
              : row.status === "suspended"
                ? t("tenants.statusSuspended")
                : row.status === "pending_deletion"
                  ? t("tenants.statusPendingDeletion")
                  : t("tenants.statusDisabled");
          return <Tag color={color}>{label}</Tag>;
        },
      },
      ...(policy.mode === "multi"
        ? ([
            {
              title: t("tenants.products"),
              dataIndex: "product_ids",
              search: false,
              width: 200,
              ellipsis: true,
              render: (_, row) => {
                const titles = (row.product_ids ?? []).map((id) => {
                  const product = products.find((item) => item.id === id);
                  if (!product) return id;
                  return (
                    product.title_i18n?.[i18n.language] ??
                    product.title_i18n?.["zh-CN"] ??
                    product.title
                  );
                });
                return titles.length ? titles.join(" / ") : "-";
              },
            },
            {
              title: t("tenants.admins"),
              dataIndex: "admin_user_ids",
              search: false,
              width: 220,
              render: (_, row) => renderAdminTags(row.admin_usernames),
            },
          ] as ProColumns<TenantRow>[])
        : []),
      {
        title: t("tenants.description"),
        dataIndex: "description",
        search: false,
        ellipsis: true,
        render: (_, row) => row.description || "-",
      },
      {
        title: t("tenants.user_count"),
        dataIndex: "user_count",
        search: false,
        width: 100,
      },
      {
        title: t("tenants.dept_count"),
        dataIndex: "dept_count",
        search: false,
        width: 100,
      },
      {
        title: t("tenants.updated_at"),
        dataIndex: "updated_at",
        search: false,
        width: 180,
        render: (_, row) => formatUnix(row.updated_at),
      },
      {
        title: t("common.operations"),
        valueType: "option",
        width: 360,
        render: (_, row) => {
          const isDefault = row.id === DEFAULT_TENANT;
          const blockedDelete =
            isDefault || row.user_count > 0 || row.dept_count > 0;
          return (
            <Space size={4}>
              <Button
                type="link"
                size="small"
                icon={<EditOutlined aria-hidden />}
                onClick={() => openEdit(row)}
              >
                {t("common.edit")}
              </Button>
              <Button
                type="link"
                size="small"
                disabled={row.status !== "active"}
                loading={
                  lifecycleMutation.isPending &&
                  lifecycleMutation.variables?.id === row.id
                }
                onClick={() =>
                  lifecycleMutation.mutate({ id: row.id, action: "suspend" })
                }
              >
                {t("tenants.suspend")}
              </Button>
              <Button
                type="link"
                size="small"
                disabled={row.status !== "suspended"}
                onClick={() =>
                  lifecycleMutation.mutate({ id: row.id, action: "resume" })
                }
              >
                {t("tenants.resume")}
              </Button>
              <Popconfirm
                title={t("tenants.requestDeleteConfirm", { name: row.name })}
                okText={t("tenants.requestDelete")}
                cancelText={t("common.cancel")}
                disabled={!["active", "suspended"].includes(row.status)}
                onConfirm={() =>
                  lifecycleMutation.mutate({
                    id: row.id,
                    action: "request-delete",
                  })
                }
              >
                <Button
                  type="link"
                  size="small"
                  danger
                  disabled={!["active", "suspended"].includes(row.status)}
                >
                  {t("tenants.requestDelete")}
                </Button>
              </Popconfirm>
              <Button
                type="link"
                size="small"
                disabled={row.status !== "pending_deletion"}
                onClick={() =>
                  lifecycleMutation.mutate({ id: row.id, action: "cancel-delete" })
                }
              >
                {t("tenants.cancelDelete")}
              </Button>
              <Button
                type="link"
                size="small"
                loading={
                  exportMutation.isPending && exportMutation.variables === row.id
                }
                onClick={() => exportMutation.mutate(row.id)}
              >
                {t("tenants.exportArchive")}
              </Button>
              <Popconfirm
                title={t("tenants.deleteConfirm", { name: row.name })}
                okText={t("common.delete")}
                cancelText={t("common.cancel")}
                disabled={blockedDelete}
                onConfirm={() => deleteMutation.mutate(row.id)}
              >
                <Button
                  type="link"
                  size="small"
                  danger
                  icon={<DeleteOutlined aria-hidden />}
                  disabled={blockedDelete}
                  loading={
                    deleteMutation.isPending && deleteMutation.variables === row.id
                  }
                >
                  {t("common.delete")}
                </Button>
              </Popconfirm>
            </Space>
          );
        },
      },
    ];
    // openEdit/deleteMutation are stable enough for option rendering.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [
    deleteMutation.isPending,
    deleteMutation.variables,
    i18n.language,
    policy.mode,
    products,
    t,
  ]);

  const viewColumns = useMemo(
    () =>
      columnsDef
        .filter((column) => column.dataIndex !== "q" && column.valueType !== "option")
        .map((column) => ({
          key: String(column.dataIndex ?? column.key ?? ""),
          label: String(column.title ?? ""),
        })),
    [columnsDef],
  );
  const listViews = useListViews("system.tenants", viewColumns, { remote: false });

  return (
    <>
      <ProTable<TenantRow>
        className="fa-protable fa-data-page fa-responsive-table"
        actionRef={actionRef}
        formRef={searchFormRef}
        rowKey="id"
        columns={columnsDef}
        search={{ labelWidth: "auto", defaultCollapsed: true }}
        options={defaultProTableOptions({
          reload: () => {
            void reload();
          },
        })}
        cardBordered
        cardProps={{ className: "fa-data-card" }}
        scroll={{ x: "max-content" }}
        toolbar={{
          title: (
            <div className="fa-protable-toolbar-start">
              <Button type="primary" icon={<PlusOutlined />} onClick={openCreate}>
                {t("tenants.add")}
              </Button>
              <span className="fa-table-subtitle">{t("tenants.hint")}</span>
            </div>
          ),
        }}
        toolBarRender={() => [
          <ListViewBar
            key="views"
            api={listViews}
            onApply={(filters) => {
              searchFormRef.current?.setFieldsValue({ q: undefined, ...filters });
              actionRef.current?.setPageInfo?.({ current: 1 });
              void actionRef.current?.reload();
            }}
            onReset={() => {
              searchFormRef.current?.resetFields();
              actionRef.current?.setPageInfo?.({ current: 1 });
              void actionRef.current?.reload();
            }}
          />,
        ]}
        pagination={{
          defaultPageSize: 20,
          showSizeChanger: true,
          showTotal: (total) => t("common.total", { total }),
        }}
        request={async (params) => {
          try {
            const page = await requestTenantPage(params as TenantTableParams);
            setLoadError(null);
            return { ...page, success: true };
          } catch (error) {
            const text = (error as Error).message;
            setLoadError(text);
            message.error(text);
            return { data: [], total: 0, success: false };
          }
        }}
        locale={{
          emptyText: loadError ? (
            <AdminState tone="error" title={loadError} />
          ) : (
            <AdminState title={t("states.noRecordsTitle")} />
          ),
        }}
      />

      <Modal
        title={editing ? t("tenants.edit") : t("tenants.add")}
        open={open}
        onCancel={() => {
          setOpen(false);
          setEditing(null);
        }}
        onOk={() => form.submit()}
        confirmLoading={saveMutation.isPending}
        okText={t("common.save")}
        cancelText={t("common.cancel")}
        width={DIALOG_WIDTHS.formModal}
        forceRender
      >
        <Typography.Paragraph type="secondary" style={{ marginTop: 0 }}>
          {editing ? t("tenants.idReadonlyHint") : t("tenants.idAutoHint")}
        </Typography.Paragraph>
        <Form
          form={form}
          layout="vertical"
          onFinish={(values) => saveMutation.mutate(values)}
          requiredMark="optional"
        >
          <div className="fa-form-grid">
            <Form.Item
              name="name"
              label={t("tenants.name")}
              rules={[{ required: true }]}
            >
              <Input data-testid="tenant-name" />
            </Form.Item>
            <Form.Item name="status" label={t("tenants.status")}>
              <Select
                options={[
                  { value: "active", label: t("tenants.statusActive") },
                  {
                    value: "disabled",
                    label: t("tenants.statusDisabled"),
                    disabled: editing?.id === DEFAULT_TENANT,
                  },
                ]}
              />
            </Form.Item>
            {policy.mode === "multi" && (
              <Form.Item
                name="product_ids"
                label={t("tenants.products")}
                rules={[
                  {
                    required: true,
                    message: t("tenants.productRequired"),
                  },
                ]}
              >
                <Select
                  mode="multiple"
                  options={products.map((product) => ({
                    value: product.id,
                    label:
                      product.title_i18n?.[i18n.language] ??
                      product.title_i18n?.["zh-CN"] ??
                      product.title,
                  }))}
                  data-testid="tenant-products"
                />
              </Form.Item>
            )}
            {!editing && (
              <>
                <Form.Item
                  name="owner_email"
                  label={t("tenants.ownerEmail")}
                  rules={[
                    { required: true, message: t("tenants.ownerEmailRequired") },
                    { type: "email" },
                  ]}
                >
                  <Input data-testid="tenant-owner-email" />
                </Form.Item>
                <Form.Item name="owner_name" label={t("tenants.ownerName")}>
                  <Input data-testid="tenant-owner-name" />
                </Form.Item>
                <Form.Item name="initial_password" label={t("tenants.initialPassword")}>
                  <Input.Password data-testid="tenant-owner-password" />
                </Form.Item>
                <Form.Item
                  name="attachment_file_ids"
                  label={t("tenants.attachments")}
                  className="fa-form-span"
                >
                  <Upload
                    multiple
                    showUploadList={false}
                    beforeUpload={(file) => uploadAttachment(file as File)}
                  >
                    <Button loading={uploadingAttachment} data-testid="tenant-attachment-upload">
                      {t("tenants.uploadAttachment")}
                    </Button>
                  </Upload>
                  <Space wrap style={{ marginTop: 8 }}>
                    {attachmentIds.map((id) => (
                      <Tag
                        key={id}
                        closable
                        onClose={() =>
                          form.setFieldValue(
                            "attachment_file_ids",
                            attachmentIds.filter((item) => item !== id),
                          )
                        }
                      >
                        {id}
                      </Tag>
                    ))}
                  </Space>
                </Form.Item>
              </>
            )}
            {editing && (
              <Form.Item
                name="admin_user_ids"
                label={t("tenants.admins")}
                extra={adminUsersErrorMessage ?? t("tenants.adminsHint")}
              >
                <Select
                  key={open ? "tenant-admins-open" : "tenant-admins-closed"}
                  mode="multiple"
                  showSearch
                  filterOption={false}
                  onSearch={(value) => setAdminSearch(value)}
                  allowClear
                  loading={adminUsersLoading}
                  status={adminUsersErrorMessage ? "error" : undefined}
                  placeholder={t("tenants.adminsPlaceholder")}
                  data-testid="tenant-admins"
                  options={adminOptions}
                />
              </Form.Item>
            )}
            <Form.Item
              name="description"
              label={t("tenants.description")}
              className="fa-form-span"
            >
              <Input.TextArea rows={3} maxLength={500} showCount />
            </Form.Item>
          </div>
        </Form>
      </Modal>
    </>
  );
}
