import { Button, Input, Space, Tree } from "antd";
import { useQuery } from "@tanstack/react-query";
import {
  useDeferredValue,
  useEffect,
  useMemo,
  useState,
  type Key,
} from "react";
import { useTranslation } from "react-i18next";
import { crudHttp } from "@/core/crud/http";
import {
  buildRoleTree,
  selectableNodeIds,
  type RoleLocale,
  type RoleNode,
} from "@/core/crud/role-tree";

/** Filter permission rows by label/code and keep ancestor chain for Tree nesting. */
export function filterPermissionRows(
  rows: RoleNode[],
  byId: Map<string, RoleNode>,
  keyword: string,
  locale: RoleLocale,
): RoleNode[] {
  const needle = keyword.trim().toLowerCase();
  if (!needle) return rows;
  const matched = new Set<string>();
  for (const row of rows) {
    const label = `${row.title_i18n?.[locale] ?? row.title}`.toLowerCase();
    if (label.includes(needle) || (row.permission ?? "").toLowerCase().includes(needle)) {
      matched.add(row.id);
    }
  }
  for (const id of [...matched]) {
    let cursor = byId.get(id);
    while (cursor?.parent_id) {
      matched.add(cursor.parent_id);
      cursor = byId.get(cursor.parent_id);
    }
  }
  return rows.filter((row) => matched.has(row.id));
}

/** Debounced + deferred search keyword used by permission / menu forests. */
export function useDeferredSearchKeyword(delayMs = 100) {
  const [keyword, setKeyword] = useState("");
  const [committedKeyword, setCommittedKeyword] = useState("");
  useEffect(() => {
    const handle = window.setTimeout(() => setCommittedKeyword(keyword), delayMs);
    return () => window.clearTimeout(handle);
  }, [delayMs, keyword]);
  const deferredKeyword = useDeferredValue(committedKeyword);
  return { keyword, setKeyword, deferredKeyword };
}

/** Multi-select permission grant tree (role `permissionTree` editor). */
export function PermissionCodesField(props: {
  value?: string[];
  onChange?: (value: string[]) => void;
}) {
  const { t, i18n } = useTranslation();
  const locale = (i18n.language === "en-US" ? "en-US" : "zh-CN") as RoleLocale;
  const { keyword, setKeyword, deferredKeyword } = useDeferredSearchKeyword();

  const { data: rows = [] } = useQuery({
    queryKey: ["admin", "permission-tree"],
    queryFn: async () => {
      const body = await crudHttp().get<{ data: RoleNode[] }>("/admin/permission-tree");
      return body.data ?? [];
    },
  });

  const byId = useMemo(() => new Map(rows.map((row) => [row.id, row])), [rows]);

  const filtered = useMemo(
    () => filterPermissionRows(rows, byId, deferredKeyword, locale),
    [byId, deferredKeyword, locale, rows],
  );

  const treeData = useMemo(
    () => buildRoleTree(filtered, locale),
    [filtered, locale],
  );
  const checked = props.value ?? [];
  const grantable = useMemo(() => new Set(rows.map((row) => row.id)), [rows]);
  const visibleSelectable = useMemo(() => selectableNodeIds(filtered), [filtered]);

  const allKeys = useMemo(() => rows.map((row) => row.id), [rows]);
  const filteredKeys = useMemo(() => filtered.map((row) => row.id), [filtered]);
  const searching = deferredKeyword.trim().length > 0;
  const autoExpandedKeys = searching ? filteredKeys : allKeys;
  const [expandedKeys, setExpandedKeys] = useState<Key[] | null>(null);

  // Re-seed only when search mode / key set content changes — never when the
  // array identity churns. Combined with motion={false}, this avoids the
  // @rc-component/tree NodeList onVisibleChange → onMotionEnd update loop.
  useEffect(() => {
    setExpandedKeys((previous) => {
      if (
        previous &&
        previous.length === autoExpandedKeys.length &&
        previous.every((key, index) => key === autoExpandedKeys[index])
      ) {
        return previous;
      }
      return autoExpandedKeys;
    });
  }, [autoExpandedKeys]);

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
              props.onChange?.([...new Set([...checked, ...visibleSelectable])])
            }
            disabled={!visibleSelectable.length}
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
          // antd defaults to collapse motion; `false` is kept (`??`), `null` is not.
          // Motion + bulk expand triggers NodeList max-update-depth (TabErrorBoundary).
          motion={false}
          expandedKeys={expandedKeys ?? autoExpandedKeys}
          onExpand={(keys) => setExpandedKeys(keys)}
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
