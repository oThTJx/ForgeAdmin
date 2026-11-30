import { CrudTable } from "./crud-table";

export function UsersPage() {
  return (
    <CrudTable
      title="用户"
      listPath="/admin/users"
      writePath="/admin/users"
      columns={[
        { title: "ID", dataIndex: "id", editable: false },
        { title: "用户名", dataIndex: "username", required: true },
        { title: "状态", dataIndex: "status" },
        { title: "部门", dataIndex: "dept_id" },
        { title: "角色", dataIndex: "role_ids" },
        { title: "密码(新建/重置)", dataIndex: "password" },
      ]}
      toBody={(row) => ({
        username: row.username,
        password: row.password || undefined,
        status: row.status || "active",
        dept_id: row.dept_id || undefined,
        role_ids:
          typeof row.role_ids === "string"
            ? String(row.role_ids)
                .split(",")
                .map((s) => s.trim())
                .filter(Boolean)
            : row.role_ids,
        allowed_entries: ["admin"],
      })}
    />
  );
}
