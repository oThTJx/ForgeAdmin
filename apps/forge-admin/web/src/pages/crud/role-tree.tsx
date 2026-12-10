import type { TreeDataNode } from "antd";

/** Node shape returned by `GET /admin/menus` / `GET /admin/permission-tree`. */
export type RoleNode = {
  id: string;
  parent_id?: string | null;
  menu_type: string;
  title: string;
  title_i18n?: Record<string, string> | null;
  permission?: string | null;
  sort?: number;
  enabled?: boolean;
};

export type RoleLocale = "zh-CN" | "en-US";

/**
 * Ids a bulk "select visible" may grant: directories only structure the tree
 * and derive no permission, so granting one is a silent no-op.
 */
export function selectableNodeIds(rows: RoleNode[]): string[] {
  return rows.filter((row) => row.menu_type !== "dir").map((row) => row.id);
}

function nodeTitle(row: RoleNode, locale: RoleLocale): TreeDataNode["title"] {
  const label = row.title_i18n?.[locale] ?? row.title;
  if (row.menu_type !== "button") return label;
  // Buttons are grant targets only: show the permission code so the grant is
  // auditable from the role editor.
  return (
    <span className="fa-perm-label">
      <span>{label}</span>
      <code>{row.permission}</code>
    </span>
  );
}

/**
 * Build the role grant tree: directories/menus nest, buttons stay checkable
 * leaves under their parent page (or directory).
 */
export function buildRoleTree(rows: RoleNode[], locale: RoleLocale): TreeDataNode[] {
  const byParent = new Map<string | null, RoleNode[]>();
  for (const row of rows) {
    const key = row.parent_id ?? null;
    byParent.set(key, [...(byParent.get(key) ?? []), row]);
  }
  const build = (parent: string | null): TreeDataNode[] =>
    (byParent.get(parent) ?? [])
      .slice()
      .sort((a, b) => (a.sort ?? 0) - (b.sort ?? 0) || a.id.localeCompare(b.id))
      .map((row) => ({
        key: row.id,
        title: nodeTitle(row, locale),
        children: build(row.id),
      }));
  return build(null);
}
