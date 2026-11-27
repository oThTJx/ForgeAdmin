import { List, useTable } from "@refinedev/antd";
import { Table, Tag } from "antd";

type AuditRow = {
  id: string;
  at?: number;
  actor_user_id?: string;
  resource_id?: string;
  action?: string;
  record_id?: string | null;
};

export function AuditList() {
  const { tableProps } = useTable<AuditRow>({
    resource: "audit",
    syncWithLocation: true,
    pagination: { pageSize: 20 },
  });

  return (
    <List title="写操作审计" canCreate={false}>
      <Table {...tableProps} rowKey="id">
        <Table.Column dataIndex="id" title="ID" width={120} ellipsis />
        <Table.Column
          dataIndex="at"
          title="时间"
          width={180}
          render={(v?: number) =>
            v ? new Date(v * 1000).toLocaleString() : "—"
          }
        />
        <Table.Column dataIndex="actor_user_id" title="操作者" width={120} />
        <Table.Column
          dataIndex="resource_id"
          title="资源"
          width={110}
          render={(v?: string) => (v ? <Tag color="green">{v}</Tag> : "—")}
        />
        <Table.Column dataIndex="action" title="动作" width={100} />
        <Table.Column dataIndex="record_id" title="记录" width={120} />
      </Table>
    </List>
  );
}
