import { Button, Input, Space, Tree } from "antd";
import { useQuery } from "@tanstack/react-query";
import { useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { crudHttp } from "@/core/crud/http";
import {
  buildRoleTree,
  selectableNodeIds,
  type RoleLocale,
  type RoleNode,
} from "@/core/crud/role-tree";

/** Multi-select permission grant tree (role `permissionTree` editor). */
export function PermissionCodesField(props: {
  value?: string[];
  onChange?: (value: string[]) => void;
}) {
  const { t, i18n } = useTranslation();
  const locale = (i18n.language === "en-US" ? "en-US" : "zh-CN") as RoleLocale;
  const [keyword, setKeyword] = useState("");
  const { data: rows = [] } = useQuery({
    queryKey: ["admin", "permission-tree"],
    queryFn: async () => {
      const body = await crudHttp().get<{ data: RoleNode[] }>("/admin/permission-tree");
      return body.data ?? [];
    },
  });

  const filtered = useMemo(() => {
    const needle = keyword.trim().toLowerCase();
    if (!needle) return rows;
    const matched = new Set<string>();
    for (const row of rows) {
      const label = `${row.title_i18n?.[locale] ?? row.title}`.toLowerCase();
      if (label.includes(needle) || (row.permission ?? "").toLowerCase().includes(needle)) {
        matched.add(row.id);
      }
    }
    const byId = new Map(rows.map((row) => [row.id, row]));
    for (const id of [...matched]) {
      let cursor = byId.get(id);
      while (cursor?.parent_id) {
        matched.add(cursor.parent_id);
        cursor = byId.get(cursor.parent_id);
      }
    }
    return rows.filter((row) => matched.has(row.id));
  }, [locale, keyword, rows]);

  const treeData = useMemo(
    () => buildRoleTree(filtered, locale),
    [filtered, locale],
  );
  const checked = props.value ?? [];
  const grantable = useMemo(() => new Set(rows.map((row) => row.id)), [rows]);

  return (
    <div className="fa-perm-tree">
      <div className="fa-perm-tree-toolbar">
        <Input.Search
          allowClear
          value={keyword}
          onChange={(event) => setKeyword(event.target.value)}
          placeholder={t("roles.permissionHint")}
        />
        <Space size={4} wrap>
          <Button
            size="small"
            type="link"
            onClick={() =>
              props.onChange?.([...new Set([...checked, ...selectableNodeIds(filtered)])])
            }
            disabled={!selectableNodeIds(filtered).length}
          >
            {t("roles.permissionSelectVisible")}
          </Button>
          <Button
            size="small"
            type="link"
            danger
            onClick={() => props.onChange?.([])}
            disabled={!checked.length}
          >
            {t("roles.permissionClearAll")}
          </Button>
        </Space>
      </div>
      <div className="fa-tree-box fa-perm-tree-box">
        <Tree
          checkable
          selectable={false}
          defaultExpandAll
          treeData={treeData}
          checkedKeys={checked}
          onCheck={(keys) => {
            const next = (Array.isArray(keys) ? keys : keys.checked)
              .map(String)
              .filter((key) => grantable.has(key));
            props.onChange?.(next);
          }}
        />
      </div>
      <div className="fa-perm-tree-meta">
        <span>{t("roles.permissionSelected", { count: checked.length })}</span>
      </div>
    </div>
  );
}

export { PermissionCodesField as MenuTreeField };
