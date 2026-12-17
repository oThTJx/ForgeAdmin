import { ApartmentOutlined, DeleteOutlined, EditOutlined, PlusOutlined } from "@ant-design/icons";
import { useIdentity } from "@/core/auth/identity";
import type { AdminRoleRow } from "@/core/http/admin-api";
import { fetchMenuTree } from "@/core/menu/runtime";
import type { MenuNode } from "@/core/menu/model";
import { DIALOG_WIDTHS } from "@/core/platform/dialogs";
import type { ProductOption } from "@/core/platform/types";
import { adminQueryKeys } from "@/core/query/keys";
import { hasPermission } from "@/core/resources/resource-registry";
import { client } from "@/runtime/forge-client";
import { tableLoading } from "@/runtime/table-loading";
import { useTabs } from "@/runtime/tab-context";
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
  dataScopeOptions,
  defaultMenuSelection,
  isForeignProductRole,
  isSystemRole,
  roleMenuTreeData,
  roleProductLabel,
  roleWriteBody,
} from "./model";

type RoleFormValues = {
  name: string;
  data_scope: string;
  remark?: string;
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
  const { openTab } = useTabs();
  const permissions = identity?.permissions ?? [];
  const canUpdate = hasPermission(permissions, "system.role", "update");
  const canDelete = hasPermission(permissions, "system.role", "delete");
  // System roles are maintained by the product itself, so the row links to the
  // product surface that owns them instead of offering an edit form. That
  // surface is deployment-only, so a tenant session never sees the shortcut.
  const canEditProduct =
    identity?.domain === "platform" &&
    hasPermission(permissions, "system.product", "update");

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
  const rows = listQuery.data?.data ?? [];
  const total = listQuery.data?.total ?? 0;

  const menusQuery = useQuery({
    queryKey: MENU_TREE_QUERY_KEY,
    queryFn: () => fetchMenuTree(client, "role"),
    staleTime: 60_000,
  });
  const menus = useMemo<MenuNode[]>(() => menusQuery.data ?? [], [menusQuery.data]);

  // Product titles come from the session's own product entry list. A session
  // that may not read it (or does not carry the product) keeps the id.
  const productRows = rows.some((row) => !row.system && Boolean(row.product_id));
  const productsQuery = useQuery({
    queryKey: adminQueryKeys.products.mine(),
    queryFn: async () => {
      const body = await client.get<{ data: ProductOption[] }>("/admin/products/mine");
      return body.data ?? [];
    },
    enabled: productRows,
    retry: false,
    staleTime: 60_000,
  });
  const products = useMemo<ProductOption[]>(
    () => productsQuery.data ?? [],
    [productsQuery.data],
  );

  const invalidate = useCallback(
    () => queryClient.invalidateQueries({ queryKey: adminQueryKeys.roles.all() }),
    [queryClient],
  );

  const openCreate = useCallback(() => {
    setEditing(null);
    setMenuIds(null);
    form.resetFields();
    form.setFieldsValue({ name: "", data_scope: "self", remark: "" });
    setOpen(true);
  }, [form]);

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
        sessionProductId: identity?.product_id,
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
  const productLabel = useCallback(
    (row: AdminRoleRow) => roleProductLabel(row, products, i18n.language, t),
    [products, i18n.language, t],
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
        title: t("roles.product"),
        key: "product",
        width: 220,
        render: (_: unknown, row: AdminRoleRow) => productLabel(row),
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
          // A deployment session lists every product's roles while the grant
          // tree is the session product's ceiling: writing a foreign row here
          // would rewrite its menu ids against the wrong tree.
          const foreign =
            !readOnly &&
            isForeignProductRole(row, identity?.domain, identity?.product_id);
          const locked = readOnly || foreign;
          // Why a locked row cannot be written; unlocked rows carry no tooltip.
          const lockedHint = readOnly
            ? t("roles.systemReadOnly")
            : foreign
              ? t("roles.switchProductToEdit")
              : null;
          const edit = (
            <Button
              type="link"
              size="small"
              icon={<EditOutlined />}
              aria-label={t("common.edit")}
              disabled={locked}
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
              disabled={locked}
            />
          );
          const editProduct = (
            <Tooltip title={t("roles.editProduct")}>
              <Button
                type="link"
                size="small"
                icon={<ApartmentOutlined />}
                aria-label={t("roles.editProduct")}
                onClick={() => openTab("/system/products")}
              />
            </Tooltip>
          );
          return (
            <Space size={4}>
              {canUpdate
                ? lockedHint
                  ? (
                      <Tooltip title={lockedHint}>
                        <span>{edit}</span>
                      </Tooltip>
                    )
                  : edit
                : null}
              {canDelete
                ? lockedHint
                  ? (
                      <Tooltip title={lockedHint}>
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
              {readOnly && canEditProduct ? editProduct : null}
            </Space>
          );
        },
      },
    ],
    [canDelete, canEditProduct, canUpdate, deleteMutation, identity, openEdit, openTab, productLabel, t],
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
