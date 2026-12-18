import { DeleteOutlined, EditOutlined, PlusOutlined } from "@ant-design/icons";
import { useIdentity } from "@/core/auth/identity";
import type { AdminRoleRow } from "@/core/http/admin-api";
import { fetchMenuTree } from "@/core/menu/runtime";
import type { MenuNode } from "@/core/menu/model";
import { DIALOG_WIDTHS } from "@/core/platform/dialogs";
import { adminQueryKeys } from "@/core/query/keys";
import { hasPermission } from "@/core/resources/resource-registry";
import { client } from "@/runtime/forge-client";
import { tableLoading } from "@/runtime/table-loading";
import { AdminPage } from "@/ui/AdminPage";
import { AdminState } from "@/ui/AdminState";
import { ListSurfacePending } from "@/ui/list-surface";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import type { TableColumnsType } from "antd";
import {
  App,
  Button,
  Form,
  Input,
  Modal,
  Popconfirm,
  Select,
  Spin,
  Space,
  Table,
  Tag,
  Tooltip,
  Tree,
  Typography,
} from "antd";
import { useCallback, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import {
  applyRoleTemplate,
  dataScopeOptions,
  defaultMenuSelection,
  isDeploymentRoleTemplate,
  isSystemRole,
  roleMenuTreeData,
  roleWriteBody,
} from "./model";

type RoleFormValues = {
  name: string;
  data_scope: string;
  remark?: string;
  /** Create-only: seeded deployment template id (platform shell). */
  template_id?: string;
};

type RoleListEnvelope = { data: AdminRoleRow[]; total: number };

const PAGE_SIZE = 20;
/**
 * Grant targets of the editor: the product ceiling **with buttons**, filtered by
 * what the session may grant. The navigation tree drops buttons, so granting one
 * would be impossible from there.
 */
const MENU_TREE_QUERY_KEY = ["admin", "menus", "role-tree"] as const;

export default function RolesPage() {
  const { t, i18n } = useTranslation();
  const { message } = App.useApp();
  const queryClient = useQueryClient();
  const { data: identity } = useIdentity();
  const permissions = identity?.permissions ?? [];
  const canUpdate = hasPermission(permissions, "system.role", "update");
  const canDelete = hasPermission(permissions, "system.role", "delete");
  const [page, setPage] = useState(1);
  const [pageSize, setPageSize] = useState(PAGE_SIZE);
  const [query, setQuery] = useState("");
  const [form] = Form.useForm<RoleFormValues>();
  const [open, setOpen] = useState(false);
  const [editing, setEditing] = useState<AdminRoleRow | null>(null);
  // `null` = untouched create form: the tree then shows every menu checked.
  const [menuIds, setMenuIds] = useState<string[] | null>(null);

  const listQuery = useQuery({
    queryKey: adminQueryKeys.roles.list(page, pageSize, query),
    queryFn: () => {
      const search = query ? `&q=${encodeURIComponent(query)}` : "";
      return client.get<RoleListEnvelope>(
        `/admin/roles?pagination[page]=${page}&pagination[pageSize]=${pageSize}${search}`,
      );
    },
  });
  const rows = useMemo(() => listQuery.data?.data ?? [], [listQuery.data]);
  const total = listQuery.data?.total ?? 0;

  const menusQuery = useQuery({
    queryKey: MENU_TREE_QUERY_KEY,
    queryFn: () => fetchMenuTree(client, "role"),
    staleTime: 60_000,
  });
  const menus = useMemo<MenuNode[]>(() => menusQuery.data ?? [], [menusQuery.data]);

  const invalidate = useCallback(
    () => queryClient.invalidateQueries({ queryKey: adminQueryKeys.roles.all() }),
    [queryClient],
  );

  const templates = useMemo(
    () => rows.filter((row) => isDeploymentRoleTemplate(row.id)),
    [rows],
  );
  const showTemplatePicker =
    identity?.domain === "platform" && !editing && templates.length > 0;

  const openCreate = useCallback(() => {
    setEditing(null);
    setMenuIds(null);
    form.resetFields();
    form.setFieldsValue({
      name: "",
      data_scope: identity?.domain === "platform" ? "all" : "self",
      remark: "",
      template_id: undefined,
    });
    setOpen(true);
  }, [form, identity?.domain]);

  const applyTemplate = useCallback(
    (templateId: string | undefined) => {
      if (!templateId) {
        setMenuIds(null);
        return;
      }
      const template = templates.find((row) => row.id === templateId);
      if (!template) return;
      const next = applyRoleTemplate(template);
      setMenuIds(next.menuIds);
      form.setFieldsValue({
        name: next.name,
        data_scope: next.data_scope,
        remark: next.remark,
      });
    },
    [form, templates],
  );

  const openEdit = useCallback(
    (row: AdminRoleRow) => {
      setEditing(row);
      setMenuIds(row.menu_ids ?? []);
      form.resetFields();
      form.setFieldsValue({
        name: row.name,
        data_scope: row.data_scope ?? "self",
        remark: row.remark ?? "",
      });
      setOpen(true);
    },
    [form],
  );

  const saveMutation = useMutation({
    mutationFn: async (input: {
      row: AdminRoleRow | null;
      values: RoleFormValues;
      menuIds: string[];
    }) => {
      const body = roleWriteBody(input.values, input.menuIds, {
        row: input.row,
        domain: identity?.domain,
      });
      if (input.row) {
        await client.put(`/admin/roles/${encodeURIComponent(input.row.id)}`, body);
      } else {
        await client.post("/admin/roles", body);
      }
    },
    onSuccess: async () => {
      message.success(t("common.saved"));
      setOpen(false);
      setEditing(null);
      setMenuIds(null);
      form.resetFields();
      await invalidate();
    },
    onError: (error: Error) => message.error(error.message),
  });

  const deleteMutation = useMutation({
    mutationFn: (row: AdminRoleRow) =>
      client.del(`/admin/roles/${encodeURIComponent(row.id)}`),
    onSuccess: async () => {
      message.success(t("common.deleted"));
      await invalidate();
    },
    onError: (error: Error) => message.error(error.message),
  });

  const submit = (values: RoleFormValues) => {
    saveMutation.mutate({
      row: editing,
      values,
      menuIds: menuIds ?? defaultMenuSelection(menus),
    });
  };

  const checkedMenus = useMemo(
    () => menuIds ?? defaultMenuSelection(menus),
    [menuIds, menus],
  );
  const treeData = useMemo(
    () => roleMenuTreeData(menus, i18n.language),
    [menus, i18n.language],
  );
  const columns = useMemo<TableColumnsType<AdminRoleRow>>(
    () => [
      {
        title: t("roles.name"),
        dataIndex: "name",
        key: "name",
        render: (name: string, row: AdminRoleRow) => (
          <Space orientation="vertical" size={0}>
            <Typography.Text strong>{name}</Typography.Text>
            {row.remark ? (
              <Typography.Text type="secondary">{row.remark}</Typography.Text>
            ) : null}
          </Space>
        ),
      },
      {
        title: t("roles.systemBadge"),
        key: "system",
        width: 110,
        render: (_: unknown, row: AdminRoleRow) =>
          isSystemRole(row) ? <Tag color="blue">{t("roles.systemBadge")}</Tag> : "-",
      },
      {
        title: t("common.operations"),
        key: "actions",
        width: 150,
        render: (_: unknown, row: AdminRoleRow) => {
          const readOnly = isSystemRole(row);
          const edit = (
            <Button
              type="link"
              size="small"
              icon={<EditOutlined />}
              aria-label={t("common.edit")}
              disabled={readOnly}
              onClick={() => openEdit(row)}
            />
          );
          const remove = (
            <Button
              type="link"
              size="small"
              danger
              icon={<DeleteOutlined />}
              aria-label={t("common.delete")}
              disabled={readOnly}
            />
          );
          return (
            <Space size={4}>
              {canUpdate
                ? readOnly
                  ? (
                      <Tooltip title={t("roles.systemReadOnly")}>
                        <span>{edit}</span>
                      </Tooltip>
                    )
                  : edit
                : null}
              {canDelete
                ? readOnly
                  ? (
                      <Tooltip title={t("roles.systemReadOnly")}>
                        <span>{remove}</span>
                      </Tooltip>
                    )
                  : (
                      <Popconfirm
                        title={t("common.confirmDelete")}
                        okText={t("common.delete")}
                        cancelText={t("common.cancel")}
                        onConfirm={() => deleteMutation.mutate(row)}
                      >
                        {remove}
                      </Popconfirm>
                    )
                : null}
            </Space>
          );
        },
      },
    ],
    [canDelete, canUpdate, deleteMutation, openEdit, t],
  );

  const hasRows = rows.length > 0;
  const firstLoad = listQuery.isPending && !hasRows;

  return (
    <AdminPage
      extra={
        canUpdate ? (
          <Button type="primary" icon={<PlusOutlined />} onClick={openCreate}>
            {t("common.create")}
          </Button>
        ) : null
      }
    >
      <Space wrap style={{ marginBottom: 12 }}>
        <Input.Search
          allowClear
          placeholder={t("common.searchPlaceholder")}
          onSearch={(value) => {
            setPage(1);
            setQuery(value.trim());
          }}
          style={{ width: 260 }}
        />
      </Space>
      <div className="fa-card fa-table-card">
        <Table<AdminRoleRow>
          className="fa-protable"
          rowKey="id"
          loading={tableLoading(listQuery.isFetching, firstLoad)}
          dataSource={rows}
          scroll={{ x: "max-content" }}
          pagination={{
            current: page,
            pageSize,
            total,
            showSizeChanger: true,
            onChange: (nextPage, nextSize) => {
              setPage(nextPage);
              setPageSize(nextSize);
            },
          }}
          locale={{
            emptyText: firstLoad ? (
              <ListSurfacePending />
            ) : listQuery.isError ? (
              <AdminState
                tone="error"
                title={t("common.loadFailed")}
                description={(listQuery.error as Error)?.message}
                action={
                  <Button onClick={() => void listQuery.refetch()}>
                    {t("common.retry")}
                  </Button>
                }
              />
            ) : (
              <AdminState title={t("common.noData")} />
            ),
          }}
          columns={columns}
        />
      </div>

      <Modal
        open={open}
        title={editing ? t("common.edit") : t("common.create")}
        onCancel={() => setOpen(false)}
        onOk={() => form.submit()}
        confirmLoading={saveMutation.isPending}
        okText={t("common.save")}
        cancelText={t("common.cancel")}
        width={DIALOG_WIDTHS.formDrawerWide}
        destroyOnHidden
      >
        <Form form={form} layout="vertical" onFinish={submit}>
          {showTemplatePicker ? (
            <Form.Item name="template_id" label={t("roles.template")}>
              <Select
                allowClear
                placeholder={t("roles.templatePlaceholder")}
                options={templates.map((row) => ({
                  value: row.id,
                  label: row.name,
                }))}
                onChange={(value) => applyTemplate(value)}
              />
            </Form.Item>
          ) : null}
          <Form.Item
            name="name"
            label={t("roles.name")}
            rules={[{ required: true, whitespace: true }]}
          >
            <Input />
          </Form.Item>
          <Form.Item name="data_scope" label={t("roles.dataScope")}>
            <Select options={dataScopeOptions(editing, t)} />
          </Form.Item>
          <Form.Item name="remark" label={t("roles.remark")}>
            <Input.TextArea rows={2} />
          </Form.Item>
          <Form.Item
            label={t("roles.grants")}
            extra={t("roles.permissionSelected", { count: checkedMenus.length })}
          >
            {menusQuery.isPending ? (
              <Spin size="small" />
            ) : menusQuery.isError ? (
              <AdminState
                tone="error"
                title={t("common.loadFailed")}
                description={(menusQuery.error as Error)?.message}
                action={
                  <Button onClick={() => void menusQuery.refetch()}>
                    {t("common.retry")}
                  </Button>
                }
              />
            ) : (
              <div className="fa-tree-box">
                <Tree
                  checkable
                  selectable={false}
                  motion={false}
                  defaultExpandAll
                  treeData={treeData}
                  checkedKeys={checkedMenus}
                  onCheck={(keys) => {
                    setMenuIds(
                      (Array.isArray(keys) ? keys : keys.checked).map(String),
                    );
                  }}
                />
              </div>
            )}
          </Form.Item>
        </Form>
      </Modal>
    </AdminPage>
  );
}
