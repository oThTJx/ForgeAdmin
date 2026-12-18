/** Strict menu contracts shared by runtime nav, role tree, and admin page. */

/** `button` nodes are grant targets only: no path/component, hidden from nav. */
export type MenuType = "dir" | "menu" | "button" | "link";
export type MenuSurface = "control" | "base" | "capability";

/** Flat API / tree node fields (no `admin_edited`). Children optional on list rows. */
export type MenuNode = {
  id: string;
  parent_id?: string | null;
  title: string;
  title_i18n?: Record<string, string> | null;
  menu_type: MenuType;
  path?: string | null;
  component_key?: string | null;
  /** Owning application (product nav grouping). */
  app_key?: string | null;
  permission?: string | null;
  icon?: string | null;
  redirect?: string | null;
  active_path?: string | null;
  link_url?: string | null;
  iframe?: boolean;
  enabled?: boolean;
  visible?: boolean;
  keep_alive?: boolean;
  fixed_tab?: boolean;
  hide_tab?: boolean;
  always_show?: boolean;
  badge_dot?: boolean;
  badge_text?: string | null;
  query_params?: Record<string, string> | null;
  description?: string | null;
  sort: number;
  owner_id?: string | null;
  surface?: MenuSurface;
  children?: MenuNode[];
};

export type MenuTreeNode = Omit<MenuNode, "children"> & {
  children: MenuTreeNode[];
};

/** Write payload — no id / owner_id / admin_edited. */
export type MenuWrite = {
  parent_id?: string | null;
  title: string;
  title_i18n?: Record<string, string>;
  menu_type: MenuType;
  path?: string | null;
  component_key?: string | null;
  /** Owning application (product nav grouping). */
  app_key?: string | null;
  permission?: string | null;
  icon?: string | null;
  redirect?: string | null;
  active_path?: string | null;
  link_url?: string | null;
  iframe?: boolean;
  enabled?: boolean;
  visible?: boolean;
  keep_alive?: boolean;
  fixed_tab?: boolean;
  hide_tab?: boolean;
  always_show?: boolean;
  badge_dot?: boolean;
  badge_text?: string | null;
  query_params?: Record<string, string>;
  description?: string | null;
  sort?: number;
  surface: MenuSurface;
};

export function menuDefaults(partial: Partial<MenuNode> & Pick<MenuNode, "id" | "title" | "menu_type" | "sort">): MenuNode {
  return {
    enabled: true,
    visible: true,
    keep_alive: true,
    always_show: true,
    iframe: false,
    fixed_tab: false,
    hide_tab: false,
    badge_dot: false,
    query_params: {},
    ...partial,
  };
}

/** Build a forest from flat rows using `parent_id`. */
export function buildMenuTree(rows: readonly MenuNode[]): MenuTreeNode[] {
  const byId = new Map<string, MenuTreeNode>();
  for (const row of rows) {
    const { children: _ignored, ...rest } = row;
    byId.set(row.id, { ...rest, children: [] });
  }
  const roots: MenuTreeNode[] = [];
  const nodes = [...byId.values()].sort(
    (a, b) => (a.sort - b.sort) || a.id.localeCompare(b.id),
  );
  for (const node of nodes) {
    const parentId = node.parent_id ?? null;
    if (parentId && byId.has(parentId)) {
      byId.get(parentId)!.children.push(node);
    } else {
      roots.push(node);
    }
  }
  const sortRec = (list: MenuTreeNode[]) => {
    list.sort((a, b) => (a.sort - b.sort) || a.id.localeCompare(b.id));
    for (const child of list) sortRec(child.children);
  };
  sortRec(roots);
  return roots;
}

export function collectDescendantIds(node: MenuTreeNode): string[] {
  const out: string[] = [];
  const walk = (n: MenuTreeNode) => {
    for (const child of n.children) {
      out.push(child.id);
      walk(child);
    }
  };
  walk(node);
  return out;
}
