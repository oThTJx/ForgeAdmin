import { CrudTable } from "./crud-table";

export function MenusPage() {
  return (
    <CrudTable
      title="菜单"
      listPath="/admin/menus"
      writePath="/admin/menus"
      columns={[
        { title: "ID", dataIndex: "id", required: true },
        { title: "父级", dataIndex: "parent_id" },
        { title: "标题", dataIndex: "title", required: true },
        { title: "路径", dataIndex: "path" },
        { title: "组件键", dataIndex: "component_key" },
        { title: "权限", dataIndex: "permission" },
        { title: "类型", dataIndex: "menu_type", required: true },
        { title: "排序", dataIndex: "sort" },
      ]}
      toBody={(row) => ({
        id: row.id,
        parent_id: row.parent_id || null,
        title: row.title,
        path: row.path || null,
        component_key: row.component_key || null,
        permission: row.permission || null,
        menu_type: row.menu_type || "menu",
        sort: Number(row.sort ?? 0),
        visible: true,
        plugin_id: row.plugin_id || null,
      })}
    />
  );
}
