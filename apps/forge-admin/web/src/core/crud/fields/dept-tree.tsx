import { TreeSelect, type TreeDataNode } from "antd";
import { useQuery } from "@tanstack/react-query";
import { useMemo } from "react";
import { useTranslation } from "react-i18next";
import { crudHttp } from "@/core/crud/http";

function buildDeptTree(
  rows: Array<{ id: string; parent_id?: string | null; name: string; sort: number }>,
): TreeDataNode[] {
  const byParent = new Map<string | null, typeof rows>();
  for (const row of rows) {
    const key = row.parent_id ?? null;
    byParent.set(key, [...(byParent.get(key) ?? []), row]);
  }
  const build = (parent: string | null): TreeDataNode[] =>
    (byParent.get(parent) ?? [])
      .slice()
      .sort((a, b) => a.sort - b.sort || a.name.localeCompare(b.name))
      .map((row) => ({
        key: row.id,
        value: row.id,
        title: row.name,
        children: build(row.id),
      }));
  return build(null);
}

export function DeptTreeField(props: {
  value?: string[];
  onChange?: (value: string[]) => void;
}) {
  const { t } = useTranslation();
  const { data: depts = [] } = useQuery({
    queryKey: ["admin", "depts", "form"],
    queryFn: async () => {
      const body = await crudHttp().get<{
        data: Array<{ id: string; parent_id?: string | null; name: string; sort: number }>;
      }>("/admin/depts?pagination[page]=1&pagination[pageSize]=500");
      return body.data ?? [];
    },
  });
  const treeData = useMemo(() => buildDeptTree(depts), [depts]);
  return (
    <TreeSelect
      treeData={treeData}
      treeCheckable
      treeCheckStrictly
      treeDefaultExpandAll
      value={props.value ?? []}
      onChange={(next) => props.onChange?.((next as string[]) ?? [])}
      placeholder={t("roles.scopeDepts")}
      style={{ width: "100%" }}
    />
  );
}
