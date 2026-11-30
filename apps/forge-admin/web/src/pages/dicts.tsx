import { Tabs } from "antd";
import { CrudTable } from "./crud-table";

export function DictsPage() {
  return (
    <Tabs
      items={[
        {
          key: "types",
          label: "字典类型",
          children: (
            <CrudTable
              title="字典类型"
              listPath="/admin/dict-types"
              writePath="/admin/dict-types"
              columns={[
                { title: "ID", dataIndex: "id", editable: false },
                { title: "编码", dataIndex: "code", required: true },
                { title: "名称", dataIndex: "name", required: true },
              ]}
            />
          ),
        },
        {
          key: "items",
          label: "字典项",
          children: (
            <CrudTable
              title="字典项"
              listPath="/admin/dict-items"
              writePath="/admin/dict-items"
              columns={[
                { title: "ID", dataIndex: "id", editable: false },
                { title: "类型编码", dataIndex: "type_code", required: true },
                { title: "标签", dataIndex: "label", required: true },
                { title: "值", dataIndex: "value", required: true },
                { title: "排序", dataIndex: "sort" },
              ]}
              toBody={(row) => ({
                id: row.id,
                type_code: row.type_code,
                label: row.label,
                value: row.value,
                sort: Number(row.sort ?? 0),
              })}
            />
          ),
        },
      ]}
    />
  );
}
